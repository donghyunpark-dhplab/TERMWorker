//! termworker-bind69 <IP address>
//!
//! Binds UDP port 69 on the given address and sends the socket back over the Unix socket on its
//! standard input (see the crate's lib.rs), then exits. The .deb gives this program, and only this
//! one, cap_net_bind_service. It takes no other argument, opens no other port and runs nothing.
//! Exit code 2: wrong arguments or standard input is not a Unix socket; 1: the answer could not be
//! sent; 0: the answer (a socket or the bind's error) was sent.

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use std::net::{IpAddr, SocketAddr};
    use std::os::fd::FromRawFd;
    use std::os::unix::net::UnixStream;
    use std::process::ExitCode;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let ip: IpAddr = match args.as_slice() {
        [one] => match one.parse() {
            Ok(ip) => ip,
            Err(_) => {
                eprintln!("termworker-bind69: not an IP address: {one}");
                return ExitCode::from(2);
            }
        },
        _ => {
            eprintln!("usage: termworker-bind69 <IP address>");
            return ExitCode::from(2);
        }
    };
    if ip.is_multicast() {
        eprintln!("termworker-bind69: a multicast address is not a TFTP server address: {ip}");
        return ExitCode::from(2);
    }
    // Standard input must be a Unix stream socket (the app's end of a socketpair).
    let mut ty: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: getsockopt writes at most `len` bytes into `ty`.
    let ok =
        unsafe { libc::getsockopt(0, libc::SOL_SOCKET, libc::SO_TYPE, (&mut ty as *mut libc::c_int).cast(), &mut len) };
    if ok != 0 || ty != libc::SOCK_STREAM {
        eprintln!("termworker-bind69: standard input is not the app's socket");
        return ExitCode::from(2);
    }
    // SAFETY: fd 0 is open (checked above) and owned by this process from here on.
    let to = unsafe { UnixStream::from_raw_fd(0) };
    match tw_bind69::bind_and_send(&to, SocketAddr::new(ip, tw_bind69::PORT)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("termworker-bind69: could not answer the app: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("termworker-bind69 is for Linux only");
    std::process::ExitCode::from(2)
}
