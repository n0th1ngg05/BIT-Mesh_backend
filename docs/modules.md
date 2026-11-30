# Module Reference

Section numbers refer to the Claude baseline document. IDs are in `open-items.md` (shown without the `OPEN-` prefix).
Crate-to-crate dependencies beyond the rules in `architecture.md` are recorded when module code starts.
The dashboard sections come from the project brief, not from the baseline documents.

## `backend/contracts`
- **Purpose:** Language-neutral message definitions
- **Belongs:** Shapes of messages crossing components
- **Does not belong:** Logic, language-specific code
- **May depend on:** None
- **Decisions:** Fields (arch.), Snappy + SSZ
- **Open items:** 030
- **Consult:** Farhan for communication; otherwise unassigned
- **Status:** not started

## `backend/contracts/test-vectors`
- **Purpose:** Shared inputs and expected results
- **Belongs:** Cases both languages must pass
- **Does not belong:** Implementation code
- **May depend on:** Contract definitions
- **Decisions:** Rule 6
- **Open items:** 030, 038
- **Consult:** Unassigned
- **Status:** not started

## `backend/config`
- **Purpose:** Settings
- **Belongs:** Agreed baseline; test overrides in a separate file
- **Does not belong:** Secrets, undecided values
- **May depend on:** None
- **Decisions:** parameters.md
- **Open items:** 001, 002
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/pool`
- **Purpose:** Mode switching, pool formation, election
- **Belongs:** Outage check, gathering, role election, no rotation
- **Does not belong:** Networking or storage code
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 1.3-1.6, 5.1, 5.2
- **Open items:** 002, 005-010
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/network`
- **Purpose:** Communication
- **Belongs:** libp2p, QUIC discovery, TCP, RLPx/BIP324, Snappy + SSZ
- **Does not belong:** Transaction or voting rules
- **May depend on:** Contracts
- **Decisions:** 3
- **Open items:** 016, 030, 035
- **Consult:** Farhan
- **Status:** not started

## `backend/node/crates/whiteboard`
- **Purpose:** Directory and whiteboard records
- **Belongs:** IP/MAC directory, whiteboard data
- **Does not belong:** Independent approval
- **May depend on:** Contracts, interfaces
- **Decisions:** 3.5, 9.3
- **Open items:** 002-004, 011
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/auth`
- **Purpose:** Identity and security
- **Belongs:** Rotating hash, 3-way hashing, HMAC, ChaCha20, nonce, keys, hardware security
- **Does not belong:** Invented key or hash schemes
- **May depend on:** Contracts, interfaces
- **Decisions:** 6, 7, 8.3
- **Open items:** 017-020, 031-034
- **Consult:** Unassigned (hardware aspects: Mizan)
- **Status:** not started

## `backend/node/crates/transaction`
- **Purpose:** Transaction fields and lifecycle
- **Belongs:** Six fields, lifecycle steps
- **Does not belong:** Concrete networking or storage
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 4
- **Open items:** 013, 015, 025, 029
- **Consult:** Prameya
- **Status:** not started

## `backend/node/crates/consensus`
- **Purpose:** Validator voting
- **Belongs:** Votes, counting, more-than-70% threshold
- **Does not belong:** Concrete networking or storage
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 2.3, 5
- **Open items:** 004, 006, 007, 026
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/ledger`
- **Purpose:** Balances and chain
- **Belongs:** Account balances; chain structure when decided
- **Does not belong:** Concrete networking or storage
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 4.1, 9.2
- **Open items:** 012, 014, 015, 025, 028
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/storage`
- **Purpose:** Storage interface
- **Belongs:** Interface for persistence
- **Does not belong:** A chosen engine before it is decided
- **May depend on:** Contracts
- **Decisions:** 9
- **Open items:** 022
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/sync`
- **Purpose:** Reintegration
- **Belongs:** Connection check, authenticated WebSocket, full transfer, offline history
- **Does not belong:** Central revalidation
- **May depend on:** Contracts, interfaces
- **Decisions:** 10
- **Open items:** 037
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/audit`
- **Purpose:** Node event logging
- **Belongs:** The agreed logged events
- **Does not belong:** Network interruption/reconnection logging
- **May depend on:** Contracts, interfaces
- **Decisions:** Audit log
- **Open items:** 041
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/app`
- **Purpose:** Runnable node
- **Belongs:** Startup, mode, wiring crates
- **Does not belong:** Business rules
- **May depend on:** All node crates
- **Decisions:** Rule 2, modes
- **Open items:** 039, 040
- **Consult:** Unassigned
- **Status:** not started

## `backend/central/processing`
- **Purpose:** Normal-mode transactions
- **Belongs:** Central transaction handling
- **Does not belong:** An assumed flow
- **May depend on:** Contracts
- **Decisions:** 1.1
- **Open items:** 027-029
- **Consult:** Unassigned
- **Status:** not started

## `backend/central/sync_intake`
- **Purpose:** Receiving pool data
- **Belongs:** Authenticated WebSocket, intake
- **Does not belong:** Node code
- **May depend on:** Contracts
- **Decisions:** 10.1, 10.3
- **Open items:** 030, 037
- **Consult:** Unassigned
- **Status:** not started

## `backend/central/revalidation`
- **Purpose:** Later validation
- **Belongs:** One-by-one validation as nodes connect
- **Does not belong:** Node code
- **May depend on:** Contracts, central records
- **Decisions:** 4.5
- **Open items:** 014, 015
- **Consult:** Unassigned
- **Status:** not started

## `backend/central/review`
- **Purpose:** Conflict review
- **Belongs:** Flag, re-confirm, cross-check, hold, manual review
- **Does not belong:** Automatic reversal
- **May depend on:** Contracts, central records
- **Decisions:** 11
- **Open items:** 015
- **Consult:** Unassigned
- **Status:** not started

## `backend/central/records`
- **Purpose:** Central records
- **Belongs:** All transaction records, audit intake
- **Does not belong:** A chosen engine before it is decided
- **May depend on:** Contracts
- **Decisions:** 7.5, audit
- **Open items:** 022
- **Consult:** Unassigned
- **Status:** not started

## `backend/dashboard/monitoring`
- **Purpose:** Dashboard views (service)
- **Belongs:** Pools, nodes, elections, votes, sync, audit
- **Does not belong:** Editing balances, votes, records
- **May depend on:** Contracts
- **Decisions:** Rules 3-4
- **Open items:** 036, 040, 041
- **Consult:** Unassigned
- **Status:** not started

## `backend/dashboard/controls`
- **Purpose:** System and simulation controls
- **Belongs:** Central connectivity, status; simulation in testbench only
- **Does not belong:** Simulation in production; editing records
- **May depend on:** Contracts
- **Decisions:** Rule 4, modes
- **Open items:** 036, 038, 040
- **Consult:** Unassigned
- **Status:** not started

## `backend/relay`
- **Purpose:** ESP32 + LoRa prototype relay
- **Belongs:** Relaying and range extension
- **Does not belong:** Ledger or consensus logic
- **May depend on:** Contracts, if needed
- **Decisions:** 8.1
- **Open items:** 021, 035
- **Consult:** Mizan
- **Status:** not started

## `frontend/pools-nodes`
- **Purpose:** Active pools and connected nodes
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** not started

## `frontend/elections-voting`
- **Purpose:** Elections, roles, voting results
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** not started

## `frontend/transactions-sync`
- **Purpose:** Approvals, rejections, synchronisation
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** not started

## `frontend/security-audit`
- **Purpose:** Suspicious activity and audit logs
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** not started

## `frontend/system-status`
- **Purpose:** Central connectivity and system status
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** not started

## `frontend/simulation`
- **Purpose:** Test-mode parameter and condition controls
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040, 038
- **Consult:** Unassigned
- **Status:** not started
