use super::*;

#[test]
fn connected_tracks_link_events() {
    let mut p = BleSecurityPolicy::new(PairingIo::KeyboardOnly);
    assert!(!p.is_connected());
    p.on_control(
        BleControl::Connected {
            bonded: false,
            encrypted: false,
        },
        0,
    );
    assert!(p.is_connected());
    assert!(!p.allows_ctaphid());
    p.on_control(BleControl::PairingPasskeyInput { retries: 0 }, 1);
    assert!(p.is_pairing());
    assert!(!p.allows_ctaphid());
    p.on_control(BleControl::PairingComplete { slot: 0 }, 2);
    assert!(p.is_connected());
    assert!(!p.is_pairing());
    p.on_control(
        BleControl::Connected {
            bonded: true,
            encrypted: true,
        },
        3,
    );
    assert!(p.allows_ctaphid());
    p.on_control(BleControl::Disconnected, 4);
    assert!(!p.is_connected());
    assert!(!p.allows_ctaphid());
}
