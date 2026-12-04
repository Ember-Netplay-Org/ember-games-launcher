//! The connection to the mods' servers: latency, loss and jitter to the relays, and whether the room
//! services answer. No login and nothing a server keeps: a relay gets QUIC packets of a version nobody
//! speaks and answers each with a version negotiation (RFC 9000 6.1); a service gets a TCP connect only.

use serde::{Deserialize, Serialize};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

/// A relay (QUIC over UDP) or a service (any TCP port) a mod uses, from the catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub name: String,
    pub host: String,
    pub port: u16,
    /// The games that use it; empty = all (the launcher's own).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Targets {
    #[serde(default)]
    pub relays: Vec<Target>,
    #[serde(default)]
    pub services: Vec<Target>,
}

impl Targets {
    pub fn is_empty(&self) -> bool {
        self.relays.is_empty() && self.services.is_empty()
    }
    /// Only what `game` uses (all of it without a game).
    pub fn for_game(&self, game: Option<&str>) -> Targets {
        let keep = |t: &&Target| t.games.is_empty() || game.is_none_or(|g| t.games.iter().any(|x| x == g));
        Targets {
            relays: self.relays.iter().filter(keep).cloned().collect(),
            services: self.services.iter().filter(keep).cloned().collect(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Relay {
    pub name: String,
    pub sent: u32,
    pub received: u32,
    /// Median round trip, ms.
    pub ms: Option<f64>,
    /// Mean change between one answer's round trip and the next, ms.
    pub jitter_ms: Option<f64>,
    /// Why nothing was measured (name not found, network down).
    pub error: Option<String>,
}

impl Relay {
    pub fn loss_percent(&self) -> f64 {
        if self.sent == 0 {
            return 0.0;
        }
        100.0 * f64::from(self.sent - self.received.min(self.sent)) / f64::from(self.sent)
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Service {
    pub name: String,
    /// Fastest of three connects, ms; None = not reached.
    pub ms: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Connection {
    pub relays: Vec<Relay>,
    pub services: Vec<Service>,
}

impl Connection {
    /// No server name could be looked up at all: no network yet (just woke from sleep) or offline.
    pub fn no_network(&self) -> bool {
        let dns = |e: &Option<String>| e.as_deref().is_some_and(|e| e.starts_with(NOT_FOUND));
        !(self.relays.is_empty() && self.services.is_empty())
            && self.relays.iter().all(|r| dns(&r.error))
            && self.services.iter().all(|s| dns(&s.error))
    }
}

const PROBES: u16 = 20;
const NOT_FOUND: &str = "name not found";
/// Tries when no name resolves at all, and the wait before the next: the network may still be
/// coming back after sleep.
const TRIES: u32 = 3;
const RETRY_AFTER: Duration = Duration::from_secs(3);
const GAP: Duration = Duration::from_millis(100);
const WAIT: Duration = Duration::from_millis(1200);

/// A QUIC long header with a version nobody speaks (0x?a?a?a?a is reserved for this), padded to the
/// 1200 bytes a server needs before it answers. The source id carries the probe number back.
pub fn probe_packet(seq: u16, tag: [u8; 6]) -> Vec<u8> {
    let mut p = vec![0u8; 1200];
    p[0] = 0xC3;
    p[1..5].copy_from_slice(&[0x1a, 0x2a, 0x3a, 0x4a]);
    p[5] = 8;
    p[6..14].copy_from_slice(&[0x45, 0x4d, 0x42, 0x52, tag[0], tag[1], tag[2], tag[3]]);
    p[14] = 8;
    p[15..17].copy_from_slice(&seq.to_be_bytes());
    p[17..23].copy_from_slice(&tag);
    p
}

/// The probe number a version negotiation answers, if `b` is one for this tag: the server puts the
/// probe's source id first, as its destination id.
pub fn answer_seq(b: &[u8], tag: [u8; 6]) -> Option<u16> {
    if b.len() < 6 + 8 || b[0] & 0x80 == 0 || b[1..5] != [0, 0, 0, 0] || b[5] != 8 {
        return None;
    }
    (b[8..14] == tag).then(|| u16::from_be_bytes([b[6], b[7]]))
}

fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    let all: Vec<SocketAddr> = (host, port).to_socket_addrs().map_err(|e| format!("{NOT_FOUND} ({e})"))?.collect();
    all.iter().find(|a| a.is_ipv4()).or(all.first()).copied().ok_or_else(|| NOT_FOUND.into())
}

fn tag() -> [u8; 6] {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let v = h.finish().to_le_bytes();
    [v[0], v[1], v[2], v[3], v[4], v[5]]
}

fn median(v: &[f64]) -> Option<f64> {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    (!s.is_empty()).then(|| if s.len() % 2 == 1 { s[s.len() / 2] } else { (s[s.len() / 2 - 1] + s[s.len() / 2]) / 2.0 })
}

/// Round trips in probe order -> (median, jitter).
pub fn stats(rtts: &[f64]) -> (Option<f64>, Option<f64>) {
    let jitter =
        (rtts.len() > 1).then(|| rtts.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (rtts.len() - 1) as f64);
    (median(rtts), jitter)
}

fn relay(t: &Target) -> Relay {
    let mut r = Relay { name: t.name.clone(), ..Default::default() };
    let run = || -> Result<(u32, Vec<Option<f64>>), String> {
        let addr = resolve(&t.host, t.port)?;
        let bind: SocketAddr = if addr.is_ipv4() { "0.0.0.0:0".parse().unwrap() } else { "[::]:0".parse().unwrap() };
        let sock = UdpSocket::bind(bind).map_err(|e| e.to_string())?;
        sock.connect(addr).map_err(|e| e.to_string())?;
        sock.set_read_timeout(Some(Duration::from_millis(10))).map_err(|e| e.to_string())?;
        let tag = tag();
        let mut sent_at: Vec<Option<Instant>> = vec![None; PROBES as usize];
        let mut rtt: Vec<Option<f64>> = vec![None; PROBES as usize];
        let start = Instant::now();
        let mut buf = [0u8; 1500];
        let mut next = 0u16;
        let end = start + GAP * u32::from(PROBES) + WAIT;
        while Instant::now() < end {
            if next < PROBES && Instant::now() >= start + GAP * u32::from(next) {
                if sock.send(&probe_packet(next, tag)).is_ok() {
                    sent_at[next as usize] = Some(Instant::now());
                }
                next += 1;
            }
            if let Ok(n) = sock.recv(&mut buf) {
                if let Some(seq) = answer_seq(&buf[..n], tag).filter(|s| *s < PROBES) {
                    if let (Some(at), None) = (sent_at[seq as usize], rtt[seq as usize]) {
                        rtt[seq as usize] = Some(at.elapsed().as_secs_f64() * 1000.0);
                    }
                }
            }
        }
        Ok((sent_at.iter().filter(|s| s.is_some()).count() as u32, rtt))
    };
    match run() {
        Ok((sent, rtt)) => {
            r.sent = sent;
            let got: Vec<f64> = rtt.into_iter().flatten().collect();
            r.received = got.len() as u32;
            (r.ms, r.jitter_ms) = stats(&got);
        }
        Err(e) => r.error = Some(e),
    }
    r
}

fn service(t: &Target) -> Service {
    let mut s = Service { name: t.name.clone(), ..Default::default() };
    match resolve(&t.host, t.port) {
        Err(e) => s.error = Some(e),
        Ok(addr) => {
            let mut best: Option<f64> = None;
            for _ in 0..3 {
                let at = Instant::now();
                match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
                    Ok(_) => {
                        let ms = at.elapsed().as_secs_f64() * 1000.0;
                        best = Some(best.map_or(ms, |b: f64| b.min(ms)));
                    }
                    Err(e) => s.error = Some(e.kind().to_string()),
                }
            }
            if best.is_some() {
                s.error = None;
            }
            s.ms = best;
        }
    }
    s
}

/// Measures every target at once (about 3 seconds). When no name resolves at all it waits and
/// tries again, up to `TRIES` times, so a check right after waking from sleep is not all failures.
pub fn measure(t: &Targets) -> Connection {
    let mut c = measure_once(t);
    for _ in 1..TRIES {
        if !c.no_network() {
            break;
        }
        std::thread::sleep(RETRY_AFTER);
        c = measure_once(t);
    }
    c
}

fn measure_once(t: &Targets) -> Connection {
    std::thread::scope(|sc| {
        let relays: Vec<_> = t.relays.iter().map(|x| sc.spawn(move || relay(x))).collect();
        let services: Vec<_> = t.services.iter().map(|x| sc.spawn(move || service(x))).collect();
        Connection {
            relays: relays.into_iter().filter_map(|h| h.join().ok()).collect(),
            services: services.into_iter().filter_map(|h| h.join().ok()).collect(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_negotiation_answers_its_probe() {
        let tag = [1, 2, 3, 4, 5, 6];
        let p = probe_packet(7, tag);
        assert_eq!(p.len(), 1200);
        // The server swaps the ids: its destination id is the probe's source id.
        let mut vn = vec![0x80 | 0x2a, 0, 0, 0, 0, 8];
        vn.extend_from_slice(&p[15..23]);
        vn.push(8);
        vn.extend_from_slice(&p[6..14]);
        vn.extend_from_slice(&[0, 0, 0, 1]);
        assert_eq!(answer_seq(&vn, tag), Some(7));
        assert_eq!(answer_seq(&vn, [9; 6]), None, "another probe's answer");
        vn[4] = 1;
        assert_eq!(answer_seq(&vn, tag), None, "not a version negotiation");
    }

    #[test]
    fn no_network_only_when_no_name_resolves() {
        let gone = || Some(format!("{NOT_FOUND} (temporary failure)"));
        let mut c = Connection {
            relays: vec![Relay { error: gone(), ..Default::default() }],
            services: vec![Service { error: gone(), ..Default::default() }],
        };
        assert!(c.no_network());
        c.services[0] = Service { ms: Some(20.0), ..Default::default() };
        assert!(!c.no_network(), "one server reached");
        c.services[0] = Service { error: Some("timed out".into()), ..Default::default() };
        assert!(!c.no_network(), "a timeout is not a missing network");
        assert!(!Connection::default().no_network(), "nothing to measure");
    }

    #[test]
    fn median_and_jitter() {
        assert_eq!(stats(&[10.0, 30.0, 20.0]), (Some(20.0), Some(15.0)));
        assert_eq!(stats(&[]), (None, None));
    }

    #[test]
    fn targets_for_a_game() {
        let t = Targets {
            relays: vec![
                Target { name: "a".into(), games: vec!["usf4".into()], ..Default::default() },
                Target { name: "b".into(), ..Default::default() },
            ],
            services: vec![Target { name: "c".into(), games: vec!["sfxt".into()], ..Default::default() }],
        };
        let u = t.for_game(Some("usf4"));
        assert_eq!(u.relays.len(), 2);
        assert!(u.services.is_empty());
        assert_eq!(t.for_game(None).services.len(), 1);
    }
}
