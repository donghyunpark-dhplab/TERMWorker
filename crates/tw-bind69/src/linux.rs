use std::io::{self, Read};
use std::mem::size_of;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// How long the app waits for the helper's answer.
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// Helper side: binds UDP `addr` and sends the result (the socket, or the bind's errno) over `to`.
/// The send's own failure is returned; a failed bind is not an error here, it is the answer.
pub fn bind_and_send(to: &UnixStream, addr: SocketAddr) -> io::Result<()> {
    match UdpSocket::bind(addr) {
        Ok(sock) => send_result(to, Ok(sock.as_raw_fd())),
        Err(e) => send_result(to, Err(e.raw_os_error().unwrap_or(libc::EIO))),
    }
}

/// Sends `Ok(fd)` (code 0 with the descriptor) or `Err(errno)` (the code, no descriptor).
pub fn send_result(to: &UnixStream, result: Result<RawFd, i32>) -> io::Result<()> {
    let code: i32 = match result {
        Ok(_) => 0,
        Err(errno) => errno.max(1),
    };
    let mut data = code.to_ne_bytes();
    let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
    // Room for one descriptor, aligned as the kernel wants (CMSG_SPACE).
    let mut cbuf = [0u64; 8];
    // SAFETY: an all-zero msghdr is valid; the pointers set below outlive the sendmsg call.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    if let Ok(fd) = result {
        // SAFETY: CMSG_SPACE/CMSG_LEN are pure arithmetic.
        let space = unsafe { libc::CMSG_SPACE(size_of::<RawFd>() as u32) } as usize;
        assert!(space <= size_of::<[u64; 8]>());
        msg.msg_control = cbuf.as_mut_ptr().cast();
        msg.msg_controllen = space as _;
        // SAFETY: msg_control points at `space` writable bytes, so the first header fits.
        unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(cmsg).cast::<RawFd>(), fd);
        }
    }
    // SAFETY: `msg` is fully set up; the socket is open for the whole call.
    let n = unsafe { libc::sendmsg(to.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    if n as usize != data.len() {
        return Err(io::Error::new(io::ErrorKind::WriteZero, "short message to the app"));
    }
    Ok(())
}

/// App side: reads the helper's answer: the socket, or the bind's error.
pub fn recv_socket(from: &UnixStream) -> io::Result<UdpSocket> {
    let mut data = [0u8; 4];
    let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
    let mut cbuf = [0u64; 8];
    // SAFETY: as in send_result.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cbuf.as_mut_ptr().cast();
    msg.msg_controllen = size_of::<[u64; 8]>() as _;
    // SAFETY: `msg` points at buffers that live through the call.
    let n = unsafe { libc::recvmsg(from.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    // Take every descriptor that came, so none leaks whatever the answer says.
    let mut got: Option<OwnedFd> = None;
    // SAFETY: walking the control buffer the kernel filled, with the libc macros.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let bytes = (*cmsg).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                let p = libc::CMSG_DATA(cmsg).cast::<RawFd>();
                for i in 0..bytes / size_of::<RawFd>() {
                    let fd = OwnedFd::from_raw_fd(std::ptr::read_unaligned(p.add(i)));
                    got.get_or_insert(fd);
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    if n as usize != data.len() {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "no answer from the port 69 helper"));
    }
    match (i32::from_ne_bytes(data), got) {
        (0, Some(fd)) => {
            let sock = UdpSocket::from(fd);
            // Only a UDP socket is accepted.
            sock.local_addr()?;
            Ok(sock)
        }
        (0, None) => Err(io::Error::new(io::ErrorKind::InvalidData, "the port 69 helper sent no socket")),
        (errno, _) => Err(io::Error::from_raw_os_error(errno)),
    }
}

/// App side: [`bind_via`] with the installed helper.
pub fn bind_via_helper(ip: IpAddr) -> io::Result<UdpSocket> {
    bind_via(Path::new(crate::HELPER), ip)
}

/// Runs `helper` for `ip` and returns the UDP socket bound to `ip`:69 it sends back. A missing
/// helper is `NotFound`; a failed bind in the helper comes back as that bind's error.
pub fn bind_via(helper: &Path, ip: IpAddr) -> io::Result<UdpSocket> {
    if !helper.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the port 69 helper is not installed"));
    }
    let (ours, theirs) = UnixStream::pair()?;
    ours.set_read_timeout(Some(ANSWER_WAIT))?;
    let mut child = Command::new(helper)
        .arg(ip.to_string())
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let answer = recv_socket(&ours);
    if answer.is_err() {
        // A helper that did not answer in time is not left behind.
        let _ = child.kill();
    }
    let status = child.wait()?;
    match answer {
        Ok(sock) => Ok(sock),
        Err(e) if e.raw_os_error().is_some() && e.kind() != io::ErrorKind::WouldBlock => Err(e),
        Err(e) => {
            let mut why = String::new();
            if let Some(mut err) = child.stderr.take() {
                let _ = err.read_to_string(&mut why);
            }
            Err(io::Error::other(format!("port 69 helper: {e} ({status}) {}", why.trim())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddrV4};

    /// The socket the helper side binds arrives on the app side and works there: a datagram sent
    /// to its address is received through the passed descriptor. Port 0 (an unprivileged one) in
    /// the test; the helper program itself only ever asks for 69.
    #[test]
    fn a_bound_socket_crosses_the_unix_socket() {
        let (app, helper) = UnixStream::pair().unwrap();
        bind_and_send(&helper, SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))).unwrap();
        drop(helper);
        let sock = recv_socket(&app).unwrap();
        let at = sock.local_addr().unwrap();
        assert_eq!(at.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert!(at.port() > 1023, "{at}");
        sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.send_to(b"rrq", at).unwrap();
        let mut buf = [0u8; 8];
        let (n, from) = sock.recv_from(&mut buf).unwrap();
        assert_eq!((&buf[..n], from), (&b"rrq"[..], peer.local_addr().unwrap()));
    }

    /// A bind that fails in the helper comes back as its error, with no socket.
    #[test]
    fn a_failed_bind_comes_back_as_its_error() {
        let busy = UdpSocket::bind("127.0.0.1:0").unwrap();
        let (app, helper) = UnixStream::pair().unwrap();
        bind_and_send(&helper, busy.local_addr().unwrap()).unwrap();
        let e = recv_socket(&app).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AddrInUse, "{e}");
    }
}
