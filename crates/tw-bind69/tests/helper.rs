//! The helper program itself (Linux only).
#![cfg(target_os = "linux")]

use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

use tw_bind69::bind_via;

/// The helper program: one IP address only, and port 69. Unprivileged (as tests run) its bind
/// is refused, and that refusal reaches the caller as PermissionDenied; with the capability or
/// as root it binds.
#[test]
fn the_helper_program_binds_only_69_and_reports_a_refusal() {
    let helper = Path::new(env!("CARGO_BIN_EXE_termworker-bind69"));
    match bind_via(helper, IpAddr::V4(Ipv4Addr::LOCALHOST)) {
        Ok(sock) => assert_eq!(sock.local_addr().unwrap().port(), tw_bind69::PORT),
        // Unprivileged: refused. (A container may allow low ports; then 69 can be taken.)
        Err(e) => assert!(matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::AddrInUse), "{e}"),
    }
    for bad in [vec![], vec!["localhost"], vec!["127.0.0.1", "70"], vec!["224.0.0.1"], vec!["127.0.0.1:6969"]] {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let out = Command::new(helper).args(&bad).stdin(Stdio::from(OwnedFd::from(theirs))).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
        ours.set_nonblocking(true).unwrap();
        let mut b = [0u8; 4];
        assert!(matches!((&ours).read(&mut b), Ok(0) | Err(_)), "{bad:?}: nothing is sent");
    }
    // Standard input that is not a socket: refused before any bind.
    let out = Command::new(helper).arg("127.0.0.1").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        matches!(bind_via(Path::new("/nonexistent/termworker-bind69"), IpAddr::V4(Ipv4Addr::LOCALHOST)), Err(e) if e.kind() == io::ErrorKind::NotFound)
    );
}
