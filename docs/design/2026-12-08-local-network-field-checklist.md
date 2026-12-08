# Local network field checklist (phase 11)

Status: **no measurement was performed.** Nothing here has run on a phone; this is the procedure for doing it [OPEN-113].

## Before going out
- Two to five Android phones (API 31 or newer for the permission rules in the code), the node app installed, location (API 31-32) or "Nearby devices" (API 33+) permission granted, Wi-Fi on, mobile data off.
- Developer note: the library does not ask for permissions; the embedding app must.

## Checks
1. **Permissions missing:** deny the permission, start the node: status must be `PermissionsMissing`, node keeps running over relay/mobile data.
2. **Existing Wi-Fi with peers:** all phones on one router: status `KeepingWifi`, no group created.
3. **No Wi-Fi, no host:** phones start together; one must host (`Hosting`) about 30 s after start, the others `Joined`.
4. **Two hosts at once:** start two phones in the same second; expect the lower address prefix to keep hosting and the other to join.
5. **Host leaves:** switch off the host; record the time until another phone hosts and the rest rejoin.
6. **Hotspot fallback:** force Wi-Fi Direct to fail if possible; record whether a local-only hotspot starts, whether the join prompt appears on the other phones, and whether the pool forms.
7. **Pool transaction over the local network:** with no internet, one approved transaction between two phones.

## Record for each run
Android version and phone model, group size, battery drain per hour with the network up, time to first join, recovery time after the host leaves, `connectivity_kind` shown in the node status, any prompt the user had to answer.

## Not known yet
Group sizes Wi-Fi Direct sustains, battery cost, recovery times, whether libp2p discovery works over the Wi-Fi Direct interface.
