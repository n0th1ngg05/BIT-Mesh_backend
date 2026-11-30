# Agreed Parameters

Sources are section numbers in the baseline documents in `Decisions Based DOCS` ("Claude doc" numbering).
Values here must match `../config/baseline.toml`.
Proposal-based working values (pending team review) are in `../config/working.toml` and listed in
`blueprints/00-master-blueprint.md` section 9.2; they are not team decisions.

| Key in baseline.toml | Value | Meaning | Source |
|---|---|---|---|
| `roles.validator_percent` | 30 | Share of pool elected as validators | 1.3, 2.2 |
| `roles.relayer_percent` | 20 | Share elected as relayers/whiteboard (disputed: OPEN-002) | 1.3 |
| `roles.validator_rotation` | false | Validators keep roles for the whole session | 5.2 |
| `consensus.approval_must_exceed_percent` | 70 | Approval needs strictly more than this share of validators | 2.3 |
| `pool.gather_window_min_minutes` | 5 | Node gathering by hopping, lower bound | 1.4 |
| `pool.gather_window_max_minutes` | 10 | Node gathering, upper bound | 1.4 |
| `pool.production_max_nodes` | 50 | Nodes per pool in production; testing has no minimum | 13 |
| `sync.window_min_minutes` | 5 | Reintegration sync window, lower bound | 10.3 |
| `sync.window_max_minutes` | 10 | Reintegration sync window, upper bound | 10.3 |
| `auth.hash_rotation_seconds` | 60 | Authentication hash rotation | 6.1 |
| `performance.target_latency_ms` | 200 | Time to approve and complete a transaction | 13 |
| `performance.max_bandwidth_mbps` | 10 | Maximum bandwidth in decentralised operation | 13 |
| `device_minimum.ram_gb` | 4 | Minimum RAM | 8.4 |
| `device_minimum.storage_lower_mb` | 200 | Storage requirement, recorded as 200-250 MB | 8.4 |
| `device_minimum.storage_upper_mb` | 250 | Upper end of that range | 8.4 |
| `device_minimum.hardware_security_required` | true | Some TPM / hardware-backed security | 8.4 |

**Not in the settings file:** throughput (no fixed target, OPEN-024); the 10% whiteboard-copy figure (OPEN-002).
Performance values are targets. None has been measured.

**Worked examples** (arithmetic, not extra parameters): 30 validators need at least 22 approvals.
With 50 nodes: 15 validators, at least 11 approvals, 10 relayers. Rounding for other sizes is OPEN-007.
