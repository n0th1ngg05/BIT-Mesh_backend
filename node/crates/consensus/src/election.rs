//! Candidate scoring, ranking and role assignment (master 8.2).
use std::collections::HashMap;

use bitmesh_contracts::{container_hash, sha256, Address, CapabilityReport, Hash32, RoleList};
use ssz_types::VariableList;

use crate::{ConsensusError, RoleParams, RoleSizes};

/// Scoring weights and attestation scores [P-05]; supplied from configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Weights {
    pub reliability: f64,
    pub processing: f64,
    pub battery: f64,
    pub security: f64,
    pub security_tee: f64,
    pub security_strongbox: f64,
}

/// A pool member with its (already verified) capability report.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub address: Address,
    pub report: CapabilityReport,
}

/// A candidate after scoring. `eligible` means the battery allows both a role and a place on stand-by.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    pub address: Address,
    pub score: f64,
    pub battery_pct: u8,
    pub eligible: bool,
}

/// Round-trip times that members reported about each other, grouped by the measured member.
#[derive(Debug, Clone, Default)]
pub struct RttMatrix {
    about: HashMap<Address, Vec<u32>>,
}

impl RttMatrix {
    /// Collect every peer measurement in the candidates' reports (self-reports are ignored).
    pub fn from_candidates(cands: &[Candidate]) -> Self {
        let mut about: HashMap<Address, Vec<u32>> = HashMap::new();
        for c in cands {
            for m in c.report.rtts.iter() {
                if m.peer != c.address {
                    about.entry(m.peer).or_default().push(m.rtt_ms);
                }
            }
        }
        RttMatrix { about }
    }

    /// Lower median of what peers measured about `a`; a member nobody measured counts as the worst.
    pub fn median(&self, a: &Address) -> u32 {
        match self.about.get(a) {
            Some(v) if !v.is_empty() => {
                let mut s = v.clone();
                s.sort_unstable();
                s[(s.len() - 1) / 2]
            }
            _ => u32::MAX,
        }
    }
}

/// Min-max scale to 0..1; when all values are equal every member gets 1.0 [P-05].
fn scale(values: &[f64]) -> Vec<f64> {
    let min = values.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    if max == min {
        return vec![1.0; values.len()];
    }
    values.iter().map(|v| (v - min) / (max - min)).collect()
}

fn security_value(attestation: u8, w: &Weights) -> f64 {
    match attestation {
        0 | 1 => w.security_tee, // a simulated device is scored like the TEE level [P-05]
        2 => w.security_strongbox,
        _ => 0.0, // unknown attestation earns nothing
    }
}

/// Score and rank candidates, best first. Input order does not matter: members are processed in address
/// order and ties break by SHA-256(address || pool_id), ascending.
pub fn rank(cands: &[Candidate], pool_id: &Hash32, w: &Weights, p: &RoleParams) -> Vec<Ranked> {
    let mut cs: Vec<&Candidate> = cands.iter().collect();
    cs.sort_by_key(|c| c.address.0);
    let matrix_rtts: Vec<u32> = cs.iter().flat_map(|c| c.report.rtts.iter().map(|m| m.rtt_ms)).collect();
    let max_rtt = matrix_rtts.iter().copied().max().unwrap_or(0) as f64;

    // reliability: what peers report about the member
    let reliability_raw: Vec<f64> = cs
        .iter()
        .map(|me| {
            let mut sum = 0.0;
            let mut count = 0usize;
            for other in cs.iter().filter(|o| o.address != me.address) {
                for m in other.report.rtts.iter().filter(|m| m.peer == me.address) {
                    let speed = if max_rtt > 0.0 { 1.0 - m.rtt_ms as f64 / max_rtt } else { 1.0 };
                    sum += (m.success_pct.min(100) as f64 / 100.0) * speed;
                    count += 1;
                }
            }
            if count == 0 { 0.0 } else { sum / count as f64 }
        })
        .collect();
    let processing_raw: Vec<f64> = cs.iter().map(|c| c.report.bench_score as f64).collect();
    let battery_raw: Vec<f64> = cs.iter().map(|c| c.report.battery_pct as f64).collect();
    let security_raw: Vec<f64> = cs.iter().map(|c| security_value(c.report.device_cert.attestation, w)).collect();

    let (rel, proc_, bat, sec) = (scale(&reliability_raw), scale(&processing_raw), scale(&battery_raw), scale(&security_raw));
    let min_battery = p.min_battery_stand.max(p.min_battery_role);
    let mut ranked: Vec<Ranked> = cs
        .iter()
        .enumerate()
        .map(|(i, c)| Ranked {
            address: c.address,
            score: w.reliability * rel[i] + w.processing * proc_[i] + w.battery * bat[i] + w.security * sec[i],
            battery_pct: c.report.battery_pct,
            eligible: c.report.battery_pct >= min_battery,
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.score.total_cmp(&a.score).then_with(|| tie_key(&a.address, pool_id).cmp(&tie_key(&b.address, pool_id)))
    });
    ranked
}

fn tie_key(a: &Address, pool_id: &Hash32) -> [u8; 32] {
    sha256(&[a.0.as_slice(), pool_id.0.as_slice()].concat()).0
}

/// Assign roles from the ranking: the best eligible members are validators, the next ones relayers; the
/// relayer with the lowest median RTT is primary and the next relayers by rank are backups.
pub fn assign_roles(ranked: &[Ranked], pool_id: &Hash32, sizes: &RoleSizes, rtts: &RttMatrix) -> Result<RoleList, ConsensusError> {
    let eligible: Vec<Address> = ranked.iter().filter(|r| r.eligible).map(|r| r.address).collect();
    if eligible.len() < sizes.v + 1 {
        return Err(ConsensusError::NotEnoughEligible { needed: sizes.v + 1, eligible: eligible.len() });
    }
    let validators = eligible[..sizes.v].to_vec();
    let relayers: Vec<Address> = eligible[sizes.v..].iter().copied().take(sizes.r.max(1)).collect();
    // lowest median RTT; ties keep the better-ranked relayer (min_by_key returns the first minimum)
    let primary = *relayers.iter().min_by_key(|a| rtts.median(a)).expect("at least one relayer");
    let backups: Vec<Address> =
        relayers.iter().copied().filter(|a| *a != primary).take(sizes.b.min(relayers.len() - 1)).collect();
    let list = |v: Vec<Address>| VariableList::new(v).expect("role lists are within the contract limit");
    Ok(RoleList { pool_id: *pool_id, validators: list(validators), relayers: list(relayers), primary, backups: list(backups) })
}

/// Ordinary members with enough battery, best rank first.
pub fn standby(ranked: &[Ranked], roles: &RoleList) -> Vec<Address> {
    ranked
        .iter()
        .filter(|r| r.eligible && !roles.validators.contains(&r.address) && !roles.relayers.contains(&r.address))
        .map(|r| r.address)
        .collect()
}

/// SHA-256 of the SSZ role list: what members vote on in the role ballot.
pub fn role_list_hash(roles: &RoleList) -> Hash32 {
    container_hash(roles)
}
