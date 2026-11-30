# BIT-Mesh Architecture

What is confirmed. Gaps are marked with IDs from `open-items.md`; values are in `parameters.md`.

## Operating model
Hybrid: centralised while the central server is reachable (flow: OPEN-027); decentralised during
disruption such as a natural calamity or internet shutdown. Built for low-power devices.

## Foundation
| Area | Decision |
|---|---|
| Chain | Custom, using Ethereum and Bitcoin as references (OPEN-012) |
| Ledger | Account-based |
| Approval | Elected validators replace every-node mempool approval |
| Network | P2P with libp2p; QUIC (UDP) only for node discovery; TCP when committing transient state |
| Secure peer protocols | Best of RLPx and BIP324 (OPEN-016) |
| Encoding | Snappy + SSZ |
| Security | 60-second rotating hash; Bloom-filter-inspired 3-way hashing with 3-key authentication; HMAC-SHA256 with ChaCha20; unique nonce per transaction; public/private keys; device hardware-backed security |
| Hardware | Smartphones are the target; ESP32 with LoRa is the prototype relay |
| Languages | Python + Rust |

## Flows
**To decentralised:** wait, then ping nearby nodes about central connectivity. One or a handful offline
forms no pool; if n report loss, they form one (OPEN-009). Gather nodes by hopping, then vote:
30% validators, 20% relayers. Validators are not rotated (this keeps the DHT of node roles simple).

**Transaction:** discover receiver (the whiteboard gives its IP/MAC) and handshake, authenticate,
commit against the sender's balance and the pool ledger's last balance. The sender sends the request to
validators and the transaction ID to the whiteboard. Validators check the last recorded balance and send
decisions to the whiteboard, which counts them. More than 70% approves, otherwise rejected. The
whiteboard coordinates and decides from votes; it never approves independently.

**Transaction fields:** unique ID, nonce, timestamp, sender address, receiver address, amount.

**Return:** a node reports central connectivity; strength and reliability are measured; an authenticated
WebSocket opens; all data from all pool nodes is synced within the window; the pool returns to central
mode. Offline devices keep their history and submit it. The whiteboard sends every detail. Central
records transactions, then validates them one by one as the nodes involved connect.

**Conflict** (central rejects a locally approved transaction): flag; re-confirm with both nodes;
cross-check validator records from before decentralisation; recalculate, then approve, or reject and
hold; manual reviewers decide after contacting both users. No immediate reversal.

## Records
| Where | Holds |
|---|---|
| Both transacting phones | Full transaction record |
| Validators | Last balance of every node IP in the pool |
| Whiteboard | IP/MAC addresses, transaction IDs and amounts, last balances, validator records, voting results (OPEN-003) |
| Central server | All transaction records |

## Access
| Who | May see |
|---|---|
| Validators | Only what validation needs, with supporting information |
| Whiteboard nodes | Complete transaction details (OPEN-003) |
| Central server | All transaction records |
| Ordinary nodes | Nothing about other nodes' transactions |

## Audit log
**Logged:** nodes joining/leaving; elections and voting records; approvals and rejections; failed
authentication and suspicious activity; whiteboard changes and synchronisation events.
**Not logged:** network interruptions and reconnections (OPEN-041).

## Components
`node/` (Rust, pool node), `central/` (Python), `dashboard/` (Python service), `frontend/`
(monitoring and research dashboard, separate from the user-facing mobile app), `relay/` (ESP32 + LoRa).
This component split is an implementation choice (decision 0001), not a team protocol decision.
The detailed build architecture is `blueprints/00-master-blueprint.md` (decision 0002, pending team review).

## Dependency rules
1. Rust and Python never import each other's code; they interact only through messages in `contracts/`.
2. Only `node/crates/app` wires crates together. `transaction`, `consensus`, `ledger` and `pool` use
   interfaces, never concrete networking or storage.
3. The frontend talks only to the dashboard service.
4. The dashboard never edits balances, votes or transaction records directly.
5. Normal and test mode run the same core code.
6. Rules implemented in both languages must pass the same test vectors.

## Modes
`BITMESH_MODE=production|testbench`, read at startup by node, central server and dashboard service.
Unset means `production`; any other value stops startup. Each part logs its mode; the dashboard shows it.

Only in `testbench`: simulation controls work; parameter overrides are read from a file separate from the
baseline, labelled and saved with each run's results; approved stand-ins may run from a `standins/`
folder in the owning module, behind its interface, labelled in results (none approved). Everything else
follows the production path. In either mode, an undecided feature fails with `undecided: OPEN-xxx`.
