//! Authenticate the established connection before sending credentials.
use std::{
    io,
    net::{Ipv4Addr, TcpStream},
};
use velto_local::manager::{Program, verify};

unsafe extern "C" {
    fn velto_owns_connection(pid: i32, server: u16, client: u16) -> i32;
}

fn owns(stream: &TcpStream, pid: u32) -> io::Result<bool> {
    let server = stream.peer_addr()?;
    let client = stream.local_addr()?;
    if server.ip() != Ipv4Addr::LOCALHOST
        || client.ip() != Ipv4Addr::LOCALHOST
        || !(1..=i32::MAX as u32).contains(&pid)
    {
        return Ok(false);
    }
    // SAFETY: only scalar values cross the ABI, both ports are in host order.
    Ok(unsafe { velto_owns_connection(pid as i32, server.port(), client.port()) } == 1)
}

/// Call after the WebSocket upgrade, so the server has accepted this socket.
/// The upgrade carries no private data. Never reconnect after verification.
pub fn check_connection(stream: &TcpStream, pid: u32, created: Option<u64>) -> io::Result<()> {
    let start = verify(pid, Program::Engine, None)?;
    if created.is_some_and(|t| t != start)
        || !owns(stream, pid)?
        || verify(pid, Program::Engine, None)? != start
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn accepted_loopback_pair_requires_both_ports_and_the_expected_engine_image() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        let pid = std::process::id();
        assert!(owns(&client, pid).unwrap());
        assert!(!owns(&client, 0).unwrap());
        assert!(!owns(&client, u32::MAX).unwrap());
        // This test process owns the accepted socket but is not velto-engine.
        assert!(check_connection(&client, pid, None).is_err());
        let other = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        assert!(!owns(&other, pid).unwrap());
        drop(accepted);
    }
}
