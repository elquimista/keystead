//! Which of a server's addresses to connect to.
//!
//! ureq tries a server's addresses one after another and gives each one seconds to answer,
//! so on a network where one kind doesn't work (IPv6, most often) every new connection
//! would wait that long. Here they're tried side by side, as browsers do (RFC 8305), and
//! the first to answer is the one ureq connects to.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{LazyLock, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// How long an address is tried alone before the next is tried beside it.
const HEAD_START: Duration = Duration::from_millis(250);

/// How long they're all tried. Less than the 10 seconds a client gives connecting, which
/// this counts towards, so that ureq still finds out why none answers.
const PATIENCE: Duration = Duration::from_secs(8);

pub(crate) type LookUp = fn(&str) -> io::Result<Vec<SocketAddr>>;

/// The addresses of a server, given as `host:port`.
pub(crate) fn look_up(server: &str) -> io::Result<Vec<SocketAddr>> {
    Ok(server.to_socket_addrs()?.collect())
}

/// The address each server last answered at, tried first the next time.
static ANSWERED: LazyLock<Mutex<HashMap<String, SocketAddr>>> = LazyLock::new(Mutex::default);

/// Finds a server's addresses with `look_up`, the one that answers first at the front.
pub(crate) fn answering_first(
    look_up: LookUp,
) -> impl Fn(&str) -> io::Result<Vec<SocketAddr>> + Send + Sync + 'static {
    move |server| {
        let mut addresses = alternating(look_up(server)?);
        if addresses.len() < 2 {
            return Ok(addresses);
        }
        let answered = || ANSWERED.lock().unwrap_or_else(PoisonError::into_inner);
        let last = answered().get(server).copied();
        if let Some(last) = last {
            to_front(&mut addresses, last);
        }
        let connects = |address, time| TcpStream::connect_timeout(&address, time).is_ok();
        if let Some(first) = first_to_answer(&addresses, connects) {
            to_front(&mut addresses, first);
            answered().insert(server.to_owned(), first);
        }
        Ok(addresses)
    }
}

/// IPv6 and IPv4 addresses by turns, starting with the kind the system put first, so that
/// several of a kind that doesn't work don't hold up the other.
fn alternating(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let ipv6_first = addresses.first().is_some_and(SocketAddr::is_ipv6);
    let (one, other): (Vec<_>, Vec<_>) = addresses
        .into_iter()
        .partition(|address| address.is_ipv6() == ipv6_first);
    let (mut one, mut other) = (one.into_iter(), other.into_iter());
    let mut turns = Vec::with_capacity(one.len() + other.len());
    while one.len() + other.len() > 0 {
        turns.extend(one.next());
        turns.extend(other.next());
    }
    turns
}

fn to_front(addresses: &mut [SocketAddr], address: SocketAddr) {
    if let Some(at) = addresses.iter().position(|other| *other == address) {
        addresses[..=at].rotate_right(1);
    }
}

/// The first of `addresses` that `connects`, each tried a moment after the one before it, or
/// as soon as one fails. `None` if none does in time.
fn first_to_answer(
    addresses: &[SocketAddr],
    connects: fn(SocketAddr, Duration) -> bool,
) -> Option<SocketAddr> {
    let until = Instant::now() + PATIENCE;
    let left = || until.saturating_duration_since(Instant::now());
    let (tell, told) = mpsc::channel();
    let mut next = addresses.iter().copied();
    let mut trying = 0;
    loop {
        if let Some(address) = next.next() {
            let (tell, time) = (tell.clone(), left());
            // One still trying when another has answered ends by itself, in `PATIENCE`.
            let started = thread::Builder::new().spawn(move || {
                let _ = tell.send((address, connects(address, time)));
            });
            trying += usize::from(started.is_ok());
        }
        if trying == 0 && next.len() == 0 {
            return None;
        }
        let wait = if next.len() > 0 {
            HEAD_START.min(left())
        } else {
            left()
        };
        match told.recv_timeout(wait) {
            Ok((address, true)) => return Some(address),
            Ok((_, false)) => trying -= 1,
            Err(_) if left().is_zero() => return None,
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(texts: &[&str]) -> Vec<SocketAddr> {
        texts.iter().map(|text| text.parse().unwrap()).collect()
    }

    /// Port 1 never answers, port 2 refuses at once, port 3 answers after 400 ms and
    /// anything else at once.
    fn connects(address: SocketAddr, time: Duration) -> bool {
        match address.port() {
            1 => thread::sleep(time),
            3 => thread::sleep(Duration::from_millis(400)),
            _ => {}
        }
        address.port() > 2
    }

    fn first(texts: &[&str]) -> (Option<String>, Duration) {
        let started = Instant::now();
        let first = first_to_answer(&addresses(texts), connects);
        (first.map(|address| address.to_string()), started.elapsed())
    }

    #[test]
    fn one_that_never_answers_costs_a_moment() {
        let (first, took) = first(&["[2001:db8::1]:1", "192.0.2.1:443"]);
        assert_eq!(first.as_deref(), Some("192.0.2.1:443"));
        assert!(took >= HEAD_START && took < PATIENCE / 4, "{took:?}");
    }

    #[test]
    fn one_that_refuses_doesnt_even_cost_that() {
        let (first, took) = first(&["[2001:db8::1]:2", "192.0.2.1:2", "192.0.2.2:443"]);
        assert_eq!(first.as_deref(), Some("192.0.2.2:443"));
        assert!(took < HEAD_START, "{took:?}");
    }

    #[test]
    fn a_slow_one_still_counts() {
        // It answers after the others were tried, which never do.
        let (first, _) = first(&["192.0.2.1:3", "192.0.2.2:1", "192.0.2.3:1"]);
        assert_eq!(first.as_deref(), Some("192.0.2.1:3"));
    }

    #[test]
    fn none_answering_is_said_once_all_have_refused_or_time_is_up() {
        let (none, took) = first(&["192.0.2.1:2", "192.0.2.2:2"]);
        assert!(none.is_none() && took < HEAD_START, "{took:?}");
        let (none, took) = first(&["192.0.2.1:1", "192.0.2.2:2"]);
        assert!(none.is_none(), "{none:?}");
        assert!(
            took >= PATIENCE && took < Duration::from_secs(10),
            "{took:?}"
        );
    }

    #[test]
    fn kinds_take_turns() {
        let mixed = addresses(&["[::1]:1", "[::2]:1", "[::3]:1", "1.1.1.1:1", "1.1.1.2:1"]);
        let turns = addresses(&["[::1]:1", "1.1.1.1:1", "[::2]:1", "1.1.1.2:1", "[::3]:1"]);
        assert_eq!(alternating(mixed), turns);
        let ipv4_first = addresses(&["1.1.1.1:1", "1.1.1.2:1", "[::1]:1"]);
        let turns = addresses(&["1.1.1.1:1", "[::1]:1", "1.1.1.2:1"]);
        assert_eq!(alternating(ipv4_first), turns);
        assert!(alternating(Vec::new()).is_empty());
    }

    #[test]
    fn the_one_that_answered_goes_first_and_the_rest_keep_their_order() {
        let mut all = addresses(&["1.1.1.1:1", "1.1.1.2:1", "1.1.1.3:1", "1.1.1.4:1"]);
        to_front(&mut all, "1.1.1.3:1".parse().unwrap());
        assert_eq!(
            all,
            addresses(&["1.1.1.3:1", "1.1.1.1:1", "1.1.1.2:1", "1.1.1.4:1"])
        );
        // One the server no longer has isn't brought back.
        to_front(&mut all, "9.9.9.9:1".parse().unwrap());
        assert_eq!(all.len(), 4);
    }
}
