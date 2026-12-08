//! Phase 11, task 1: what the phone reports about its active network.
use bitmesh_app::connectivity::{parse_report, Connectivity, ConnectivityCell, ConnectivityKind};

#[test]
fn every_kind_name_round_trips_and_an_unknown_one_is_refused() {
    for k in [ConnectivityKind::None, ConnectivityKind::Wifi, ConnectivityKind::Hotspot, ConnectivityKind::WifiDirect, ConnectivityKind::Cellular, ConnectivityKind::Other] {
        assert_eq!(ConnectivityKind::parse(k.as_str()), Ok(k));
    }
    assert_eq!(ConnectivityKind::parse("none"), Ok(ConnectivityKind::None));
    assert_eq!(ConnectivityKind::parse("wifi_direct"), Ok(ConnectivityKind::WifiDirect));
    assert!(ConnectivityKind::parse("WIFI").is_err(), "names are exact");
    assert!(ConnectivityKind::parse("").is_err());
    assert!(ConnectivityKind::parse("ethernet").is_err());
}

#[test]
fn a_report_carries_no_hash_or_exactly_eight_bytes() {
    let c = parse_report("wifi", &[]).unwrap();
    assert_eq!(c, Connectivity { kind: ConnectivityKind::Wifi, ssid_hash: None });
    let c = parse_report("hotspot", &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    assert_eq!(c.ssid_hash, Some([1, 2, 3, 4, 5, 6, 7, 8]));
    assert_eq!(c.ssid_hash_hex().as_deref(), Some("0102030405060708"));
    assert!(parse_report("wifi", &[1, 2, 3]).unwrap_err().contains("8 bytes"));
    assert!(parse_report("wifi", &[0; 9]).is_err());
    assert!(parse_report("satellite", &[]).unwrap_err().contains("satellite"));
}

#[test]
fn a_network_with_no_name_to_hide_reports_no_hash_even_if_given_one() {
    // cellular and none have no network name: a hash given with them is a mistake of the host, not stored
    assert!(parse_report("cellular", &[1; 8]).unwrap().ssid_hash.is_none());
    assert!(parse_report("none", &[1; 8]).unwrap().ssid_hash.is_none());
}

#[test]
fn the_cell_keeps_the_latest_report_and_when_it_changed() {
    let cell = ConnectivityCell::default();
    assert_eq!(cell.get(), None);
    let wifi = parse_report("wifi", &[9; 8]).unwrap();
    cell.set(wifi, 1_000);
    assert_eq!(cell.get(), Some((wifi, 1_000)));
    cell.set(wifi, 5_000); // the same network again: the time of the change stays
    assert_eq!(cell.get(), Some((wifi, 1_000)));
    let direct = parse_report("wifi_direct", &[]).unwrap();
    cell.set(direct, 7_000);
    assert_eq!(cell.get(), Some((direct, 7_000)));
}
