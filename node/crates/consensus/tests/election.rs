//! Phase 2, task 5: scoring, ranking, role assignment, standby (master 8.2).
use bitmesh_consensus::*;
use bitmesh_contracts::samples::{addr, capability_report, h32};
use bitmesh_contracts::{Address, CapabilityReport, PeerRtt};
use ssz_types::VariableList;

fn params() -> RoleParams {
    RoleParams {
        validator_percent: 30, relayer_percent: 20, backup_percent: 10, min_validators: 4, approval_exceed_percent: 70,
        min_battery_stand: 30, min_battery_role: 15, testbench_small: false,
    }
}

fn weights() -> Weights {
    Weights { reliability: 0.30, processing: 0.25, battery: 0.25, security: 0.20, security_tee: 0.7, security_strongbox: 1.0 }
}

/// Candidate `i` (address `addr(i)`), with chosen battery, benchmark, attestation and measurements of peers.
fn cand(i: u8, battery: u8, bench: u32, attestation: u8, rtts: &[(u8, u32, u8)]) -> Candidate {
    let mut report: CapabilityReport = capability_report(i);
    report.battery_pct = battery;
    report.bench_score = bench;
    report.device_cert.attestation = attestation;
    report.device_cert.address = addr(i);
    report.rtts = VariableList::new(
        rtts.iter().map(|&(p, rtt, ok)| PeerRtt { peer: addr(p), rtt_ms: rtt, success_pct: ok }).collect(),
    )
    .unwrap();
    Candidate { address: addr(i), report }
}

/// `n` candidates, all alike except benchmark (higher index = higher score), everybody measuring everybody at 50 ms.
fn pool_of(n: u8) -> Vec<Candidate> {
    (1..=n)
        .map(|i| {
            let rtts: Vec<(u8, u32, u8)> = (1..=n).filter(|&j| j != i).map(|j| (j, 50, 100)).collect();
            cand(i, 90, 1000 + 100 * i as u32, 2, &rtts)
        })
        .collect()
}

fn ranked_addresses(r: &[Ranked]) -> Vec<Address> {
    r.iter().map(|x| x.address).collect()
}

#[test]
fn identical_members_all_score_one() {
    let cands: Vec<_> = (1..=4u8).map(|i| cand(i, 80, 500, 2, &[])).collect();
    // reliability: nobody is measured, so every raw value is equal (0) and scales to 1.0, as do the others
    let r = rank(&cands, &h32(1), &weights(), &params());
    for x in &r {
        assert!((x.score - 1.0).abs() < 1e-9, "score {}", x.score);
    }
}

#[test]
fn score_is_the_weighted_sum_of_min_max_scaled_factors() {
    // a: battery 100, bench 2000, strongbox; b: battery 50, bench 1000, tee. Nobody reports RTTs.
    let a = cand(1, 100, 2000, 2, &[]);
    let b = cand(2, 50, 1000, 1, &[]);
    let r = rank(&[a, b], &h32(1), &weights(), &params());
    let (ra, rb) = (&r[0], &r[1]);
    assert_eq!(ra.address, addr(1));
    // reliability equal (1.0 for both), processing 1 vs 0, battery 1 vs 0, security 1 vs 0 (0.7 and 1.0 scaled)
    assert!((ra.score - (0.30 + 0.25 + 0.25 + 0.20)).abs() < 1e-9, "{}", ra.score);
    assert!((rb.score - 0.30).abs() < 1e-9, "{}", rb.score);
}

#[test]
fn reliability_uses_what_peers_report_about_the_node() {
    // node 1 is reported good (low rtt, 100%), node 2 reported bad (high rtt, 60%), by nodes 3 and 4
    let c1 = cand(1, 80, 500, 2, &[]);
    let c2 = cand(2, 80, 500, 2, &[]);
    let c3 = cand(3, 80, 500, 2, &[(1, 10, 100), (2, 200, 60)]);
    let c4 = cand(4, 80, 500, 2, &[(1, 20, 100), (2, 200, 60)]);
    let r = rank(&[c1, c2, c3, c4], &h32(1), &weights(), &params());
    let pos = |a: u8| r.iter().position(|x| x.address == addr(a)).unwrap();
    assert!(pos(1) < pos(2), "well-measured node ranks above badly-measured node");
}

#[test]
fn ranking_is_independent_of_input_order() {
    let mut cands = pool_of(12);
    let base = ranked_addresses(&rank(&cands, &h32(1), &weights(), &params()));
    cands.reverse();
    assert_eq!(ranked_addresses(&rank(&cands, &h32(1), &weights(), &params())), base);
    cands.rotate_left(5);
    assert_eq!(ranked_addresses(&rank(&cands, &h32(1), &weights(), &params())), base);
}

#[test]
fn ties_break_by_hash_of_address_and_pool_id() {
    let cands: Vec<_> = (1..=6u8).map(|i| cand(i, 80, 500, 2, &[])).collect();
    let pool = h32(7);
    let r = ranked_addresses(&rank(&cands, &pool, &weights(), &params()));
    let mut expected: Vec<Address> = cands.iter().map(|c| c.address).collect();
    expected.sort_by_key(|a| bitmesh_contracts::sha256(&[a.0.as_slice(), pool.0.as_slice()].concat()));
    assert_eq!(r, expected);
    let other = ranked_addresses(&rank(&cands, &h32(8), &weights(), &params()));
    assert_ne!(r, other, "a different pool id changes the tie-break order");
}

#[test]
fn low_battery_is_never_a_validator_or_relayer() {
    let mut cands = pool_of(10);
    // make node 10 (the best by benchmark) low on battery
    cands[9].report.battery_pct = 20;
    let ranked = rank(&cands, &h32(1), &weights(), &params());
    let sizes = role_sizes(10, &params());
    let roles = assign_roles(&ranked, &h32(1), &sizes, &RttMatrix::from_candidates(&cands)).unwrap();
    assert!(!roles.validators.contains(&addr(10)));
    assert!(!roles.relayers.contains(&addr(10)));
    assert!(!standby(&ranked, &roles).contains(&addr(10)), "20% is below the stand-by threshold of 30%");
}

#[test]
fn below_role_threshold_is_excluded_from_standby_even_if_above_stand_threshold() {
    // an unusual configuration (stand 10 < role 15): 12% passes "stand" but not "role"
    let p = RoleParams { min_battery_stand: 10, min_battery_role: 15, ..params() };
    let mut cands = pool_of(10);
    cands[0].report.battery_pct = 12;
    cands[1].report.battery_pct = 16;
    let ranked = rank(&cands, &h32(1), &weights(), &p);
    let roles = assign_roles(&ranked, &h32(1), &role_sizes(10, &p), &RttMatrix::from_candidates(&cands)).unwrap();
    let sb = standby(&ranked, &roles);
    assert!(!sb.contains(&addr(1)), "12% is below the role threshold");
    assert!(!roles.validators.contains(&addr(1)));
}

#[test]
fn role_counts_and_disjointness() {
    let cands = pool_of(50);
    let ranked = rank(&cands, &h32(1), &weights(), &params());
    let sizes = role_sizes(50, &params());
    let roles = assign_roles(&ranked, &h32(1), &sizes, &RttMatrix::from_candidates(&cands)).unwrap();
    assert_eq!(roles.validators.len(), 15);
    assert_eq!(roles.relayers.len(), 10);
    assert_eq!(roles.backups.len(), 5);
    for v in roles.validators.iter() {
        assert!(!roles.relayers.contains(v));
    }
    assert!(roles.relayers.contains(&roles.primary));
    for b in roles.backups.iter() {
        assert!(roles.relayers.contains(b));
        assert_ne!(*b, roles.primary);
    }
    // validators are the top 15 by rank, relayers the next 10
    let order = ranked_addresses(&ranked);
    assert_eq!(roles.validators.iter().copied().collect::<Vec<_>>(), order[..15].to_vec());
    assert_eq!(roles.relayers.iter().copied().collect::<Vec<_>>(), order[15..25].to_vec());
}

#[test]
fn primary_is_the_relayer_with_the_lowest_median_rtt() {
    // 10 nodes, 4 validators, 2 relayers. Ranking uses no measurements (benchmark decides): validators
    // 10,9,8,7 and relayers 6,5. Peers then measure node 5 fast and node 6 slow.
    let base: Vec<Candidate> = (1..=10u8).map(|i| cand(i, 90, 1000 + 100 * i as u32, 2, &[])).collect();
    let measured: Vec<Candidate> = (1..=10u8)
        .map(|i| {
            let mut rtts = vec![];
            if i != 5 { rtts.push((5u8, 20u32, 100u8)); }
            if i != 6 { rtts.push((6u8, 90u32, 100u8)); }
            cand(i, 90, 1000 + 100 * i as u32, 2, &rtts)
        })
        .collect();
    let ranked = rank(&base, &h32(1), &weights(), &params());
    let roles = assign_roles(&ranked, &h32(1), &role_sizes(10, &params()), &RttMatrix::from_candidates(&measured)).unwrap();
    assert_eq!(roles.relayers.iter().copied().collect::<Vec<_>>(), vec![addr(6), addr(5)]);
    assert_eq!(roles.primary, addr(5));
    assert_eq!(roles.backups.iter().copied().collect::<Vec<_>>(), vec![addr(6)]);
}

#[test]
fn standby_lists_ordinary_members_with_enough_battery_by_rank() {
    let mut cands = pool_of(12);
    cands[0].report.battery_pct = 40; // node 1: ordinary, battery ok
    cands[1].report.battery_pct = 25; // node 2: ordinary, battery too low
    let ranked = rank(&cands, &h32(1), &weights(), &params());
    let roles = assign_roles(&ranked, &h32(1), &role_sizes(12, &params()), &RttMatrix::from_candidates(&cands)).unwrap();
    let sb = standby(&ranked, &roles);
    assert!(sb.contains(&addr(1)));
    assert!(!sb.contains(&addr(2)));
    for a in &sb {
        assert!(!roles.validators.contains(a) && !roles.relayers.contains(a));
    }
    // order follows rank
    let order = ranked_addresses(&ranked);
    let positions: Vec<usize> = sb.iter().map(|a| order.iter().position(|x| x == a).unwrap()).collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn too_few_eligible_members_is_an_error_not_a_guess() {
    let mut cands = pool_of(10);
    for c in cands.iter_mut().take(8) {
        c.report.battery_pct = 20; // only 2 eligible, 4 validators needed
    }
    let ranked = rank(&cands, &h32(1), &weights(), &params());
    let err = assign_roles(&ranked, &h32(1), &role_sizes(10, &params()), &RttMatrix::from_candidates(&cands)).unwrap_err();
    assert!(matches!(err, ConsensusError::NotEnoughEligible { .. }), "{err:?}");
}

#[test]
fn role_list_hash_changes_with_any_change() {
    let cands = pool_of(10);
    let ranked = rank(&cands, &h32(1), &weights(), &params());
    let roles = assign_roles(&ranked, &h32(1), &role_sizes(10, &params()), &RttMatrix::from_candidates(&cands)).unwrap();
    let h = role_list_hash(&roles);
    assert_eq!(h, role_list_hash(&roles.clone()));
    let mut other = roles.clone();
    other.primary = roles.backups.first().copied().unwrap_or(roles.primary);
    if other != roles {
        assert_ne!(h, role_list_hash(&other));
    }
    let mut other_pool = roles.clone();
    other_pool.pool_id = h32(2);
    assert_ne!(h, role_list_hash(&other_pool));
}
