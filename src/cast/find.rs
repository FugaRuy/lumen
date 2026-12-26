//! Which TVs and speakers are on this Wi-Fi: Chromecasts and TVs with Google's casting built in (mDNS), and other TVs (DLNA, by SSDP).
//! Asked from a door of its own, so the answers come straight back to it and nothing has to be opened on the phone for them.
use super::{Device, Kind};
use anyhow::{anyhow, Result};
use std::{collections::HashMap, net::{IpAddr, Ipv4Addr, SocketAddr}, time::Duration};
use tokio::{net::UdpSocket, sync::mpsc::UnboundedSender};

const CAST: &str = "_googlecast._tcp.local";

/// The phone's own addresses on networks at home (Wi-Fi, a cable), not mobile data's or a VPN's.
fn homes() -> Vec<Ipv4Addr> {
    let all = if_addrs::get_if_addrs().unwrap_or_default();
    let usable = |i: &if_addrs::Interface| !i.is_loopback() && !["tun", "ppp", "rmnet", "ccmni", "wg", "tap", "docker", "veth"].iter().any(|p| i.name.starts_with(p));
    let mut v: Vec<Ipv4Addr> = all.iter().filter(|i| usable(i)).filter_map(|i| match i.ip() { IpAddr::V4(a) if !a.is_link_local() => Some(a), _ => None }).collect();
    if std::env::var_os("LUMEN_CAST_HERE").is_some() { v = vec![Ipv4Addr::LOCALHOST]; } // (tests, with pretend devices on this computer)
    v
}

/// Asks around for `long`, telling about each device as it answers. Ends early when nobody listens any more.
pub async fn look(http: reqwest::Client, long: Duration, tell: UnboundedSender<Device>) -> Result<()> {
    let homes = homes();
    if homes.is_empty() { return Err(anyhow!("Your phone isn't on Wi-Fi")); }
    let mut all = tokio::task::JoinSet::new();
    for home in homes {
        all.spawn(chromecasts(home, long, tell.clone()));
        all.spawn(tvs(http.clone(), home, long, tell.clone()));
    }
    while all.join_next().await.is_some() {}
    Ok(())
}

fn port(name: &str, usual: u16) -> u16 { std::env::var(name).ok().and_then(|p| p.parse().ok()).unwrap_or(usual) }
/// Where a question goes that everyone on the network hears (tests: only this computer).
fn everyone(home: Ipv4Addr, group: Ipv4Addr, var: &str, usual: u16) -> SocketAddr { SocketAddr::from((if home.is_loopback() { home } else { group }, port(var, usual))) }

async fn chromecasts(home: Ipv4Addr, long: Duration, tell: UnboundedSender<Device>) -> Result<()> {
    let s = UdpSocket::bind((home, 0)).await?;
    let to = everyone(home, Ipv4Addr::new(224, 0, 0, 251), "LUMEN_CAST_MDNS", 5353);
    let ask = question(CAST);
    let mut known: HashMap<String, Records> = HashMap::new();
    let mut buf = vec![0u8; 9000];
    let end = tokio::time::Instant::now() + long;
    let mut again = tokio::time::interval(Duration::from_millis(1500));
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(end) => return Ok(()),
            _ = tell.closed() => return Ok(()),
            _ = again.tick() => { let _ = s.send_to(&ask, to).await; }
            r = s.recv_from(&mut buf) => {
                let Ok((n, from)) = r else { continue };
                let Some(new) = answers(&buf[..n]) else { continue };
                let had = known.entry(from.ip().to_string()).or_default();
                had.merge(new);
                for d in had.devices(from.ip()) { let _ = tell.send(d); }
            }
        }
    }
}

// ---------------------------------------------------------------- the little of DNS that's needed

fn question(name: &str) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in name.split('.') { q.push(part.len() as u8); q.extend(part.as_bytes()); }
    q.extend([0, 0, 12, 0x80, 1]); // PTR, and "answer me directly"
    q
}

#[derive(Default, Debug)]
pub struct Records {
    /// instance name → (host, port)
    srv: HashMap<String, (String, u16)>,
    txt: HashMap<String, HashMap<String, String>>,
    a: HashMap<String, Ipv4Addr>,
}

impl Records {
    fn merge(&mut self, o: Records) { self.srv.extend(o.srv); self.txt.extend(o.txt); self.a.extend(o.a); }
    fn devices(&self, from: IpAddr) -> Vec<Device> {
        self.srv.iter().filter(|(name, _)| name.ends_with(CAST)).map(|(name, (host, port))| {
            let none = HashMap::new();
            let t = self.txt.get(name).unwrap_or(&none);
            let get = |k: &str| t.get(k).cloned().unwrap_or_default();
            let short = name.trim_end_matches(CAST).trim_end_matches('.').to_string();
            let can: u32 = get("ca").parse().unwrap_or(1);
            Device {
                id: format!("cast:{}", if get("id").is_empty() { short.clone() } else { get("id") }),
                name: if get("fn").is_empty() { short } else { get("fn") },
                model: get("md"),
                at: SocketAddr::new(self.a.get(host).map(|a| IpAddr::V4(*a)).unwrap_or(from), *port),
                picture: can & 1 == 1, // (a speaker has no screen)
                kind: Kind::Cast,
            }
        }).collect()
    }
}

pub fn answers(b: &[u8]) -> Option<Records> {
    let n = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize);
    if b.get(2)? & 0x80 == 0 { return None; } // a question of someone else
    let (questions, records) = (n(4)?, n(6)? + n(8)? + n(10)?);
    let mut at = 12;
    for _ in 0..questions { at = name(b, at)?.1 + 4; }
    let mut out = Records::default();
    for _ in 0..records.min(200) {
        let (who, next) = name(b, at)?;
        let (typ, len) = (n(next)?, n(next + 8)?);
        let data = next + 10;
        let d = b.get(data..data + len)?;
        match typ {
            1 if len == 4 => { out.a.insert(who, Ipv4Addr::new(d[0], d[1], d[2], d[3])); }
            16 => {
                let (mut i, mut t) = (0, HashMap::new());
                while i < d.len() {
                    let l = d[i] as usize;
                    let Some(s) = d.get(i + 1..i + 1 + l) else { break };
                    if let Some((k, v)) = String::from_utf8_lossy(s).split_once('=') { t.insert(k.to_lowercase(), v.to_string()); }
                    i += 1 + l;
                }
                out.txt.insert(who, t);
            }
            33 if len > 6 => { out.srv.insert(who, (name(b, data + 6)?.0, n(data + 4)? as u16)); }
            _ => {}
        }
        at = data + len;
    }
    Some(out)
}

/// A name, which may point at an earlier one. Gives where the reading goes on.
fn name(b: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut out, mut after, mut jumps) = (String::new(), None, 0);
    loop {
        let l = *b.get(at)? as usize;
        if l == 0 { at += 1; break; }
        if l & 0xc0 == 0xc0 {
            after.get_or_insert(at + 2);
            jumps += 1;
            if jumps > 20 { return None; }
            at = (l & 0x3f) << 8 | *b.get(at + 1)? as usize;
            continue;
        }
        if !out.is_empty() { out.push('.'); }
        out.push_str(&String::from_utf8_lossy(b.get(at + 1..at + 1 + l)?));
        if out.len() > 1000 { return None; }
        at += 1 + l;
    }
    Some((out, after.unwrap_or(at)))
}

// ---------------------------------------------------------------- other TVs

async fn tvs(http: reqwest::Client, home: Ipv4Addr, long: Duration, tell: UnboundedSender<Device>) -> Result<()> {
    let s = UdpSocket::bind((home, 0)).await?;
    let to = everyone(home, Ipv4Addr::new(239, 255, 255, 250), "LUMEN_CAST_SSDP", 1900);
    let mut seen = std::collections::HashSet::new();
    let mut buf = vec![0u8; 4000];
    let end = tokio::time::Instant::now() + long;
    let mut again = tokio::time::interval(Duration::from_millis(2000));
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(end) => return Ok(()),
            _ = tell.closed() => return Ok(()),
            _ = again.tick() => for what in ["urn:schemas-upnp-org:device:MediaRenderer:1", "urn:schemas-upnp-org:service:AVTransport:1"] {
                let _ = s.send_to(format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {what}\r\n\r\n").as_bytes(), to).await;
            },
            r = s.recv_from(&mut buf) => {
                let Ok((n, from)) = r else { continue };
                let Some(at) = location(&String::from_utf8_lossy(&buf[..n])) else { continue };
                // (only what the device itself says about itself)
                if !reqwest::Url::parse(&at).is_ok_and(|u| u.host_str() == Some(&from.ip().to_string())) || !seen.insert(at.clone()) { continue; }
                let (http, tell) = (http.clone(), tell.clone());
                tokio::spawn(async move {
                    let xml = http.get(&at).timeout(Duration::from_secs(4)).send().await?.text().await?;
                    if let Some(d) = describe(&at, from.ip(), &xml) { let _ = tell.send(d); }
                    anyhow::Ok(())
                });
            }
        }
    }
}

fn location(answer: &str) -> Option<String> {
    answer.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("location")).map(|(_, v)| v.trim().to_string())).filter(|u| u.starts_with("http://"))
}

pub fn describe(at: &str, ip: IpAddr, xml: &str) -> Option<Device> {
    let doc = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}').trim()).ok()?;
    let text = |n: roxmltree::Node, k: &str| n.children().find(|c| c.tag_name().name() == k).and_then(|c| c.text()).unwrap_or("").trim().to_string();
    let base = doc.descendants().find(|n| n.tag_name().name() == "URLBase").and_then(|n| n.text()).filter(|b| b.starts_with("http")).unwrap_or(at);
    let base = reqwest::Url::parse(base).ok()?;
    let service = |kind: &str| doc.descendants().filter(|n| n.tag_name().name() == "service").find(|s| text(*s, "serviceType").contains(kind))
        .and_then(|s| Some((base.join(&text(s, "controlURL")).ok()?.to_string(), text(s, "serviceType"))));
    let transport = service(":AVTransport:")?;
    let dev = doc.descendants().find(|n| n.tag_name().name() == "device" && n.descendants().any(|s| s.tag_name().name() == "serviceType" && s.text().is_some_and(|t| t.contains(":AVTransport:"))))?;
    let port = base.port_or_known_default()?;
    // Its controls are on the device itself, nowhere else.
    if reqwest::Url::parse(&transport.0).ok()?.host_str() != Some(&ip.to_string()) { return None; }
    Some(Device {
        id: format!("dlna:{}", text(dev, "UDN")),
        name: Some(text(dev, "friendlyName")).filter(|n| !n.is_empty()).unwrap_or_else(|| text(dev, "modelName")),
        model: text(dev, "modelName"),
        at: SocketAddr::new(ip, port),
        picture: true,
        kind: Kind::Dlna { transport, rendering: service(":RenderingControl:"), manager: service(":ConnectionManager:") },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer as a Chromecast gives it, with names that point back to earlier ones.
    #[test]
    fn a_chromecast_answers() {
        let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3];
        let service = b.len();
        for p in CAST.split('.') { b.push(p.len() as u8); b.extend(p.as_bytes()); }
        b.push(0);
        b.extend([0, 12, 0, 1, 0, 0, 0, 120]);
        let inst = b"Chromecast-1234";
        b.extend(((inst.len() + 3) as u16).to_be_bytes());
        let me = b.len();
        b.push(inst.len() as u8); b.extend(inst); b.extend([0xc0, service as u8]);
        let point = |b: &mut Vec<u8>, at: usize| b.extend([0xc0 | (at >> 8) as u8, at as u8]);
        point(&mut b, me); b.extend([0, 16, 0x80, 1, 0, 0, 0, 120]);
        let txt: Vec<u8> = ["id=abc", "md=Chromecast Ultra", "fn=Living room", "ca=463365"].iter().flat_map(|s| { let mut v = vec![s.len() as u8]; v.extend(s.as_bytes()); v }).collect();
        b.extend((txt.len() as u16).to_be_bytes()); b.extend(&txt);
        point(&mut b, me); b.extend([0, 33, 0x80, 1, 0, 0, 0, 120]);
        let host = b"abc-host";
        b.extend(((6 + host.len() + 2 + 6) as u16).to_be_bytes()); b.extend([0, 0, 0, 0, 0x1f, 0x49]);
        let h = b.len();
        b.push(host.len() as u8); b.extend(host); b.push(5); b.extend(b"local"); b.push(0);
        b.truncate(b.len()); // (its length is what was said above: 1+8+1+5+1 = 16)
        point(&mut b, h); b.extend([0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 192, 168, 1, 40]);
        let r = answers(&b).expect("readable");
        let d = r.devices("192.168.1.9".parse().unwrap());
        assert_eq!(d.len(), 1, "{r:?}");
        assert_eq!((d[0].name.as_str(), d[0].model.as_str(), d[0].at.to_string().as_str(), d[0].picture), ("Living room", "Chromecast Ultra", "192.168.1.40:8009", true));
        assert_eq!(d[0].id, "cast:abc");
        // Cut off anywhere: no panic.
        for n in 0..b.len() { let _ = answers(&b[..n]); }
        // A name that points at itself.
        assert!(answers(&[0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0xc0, 12, 0, 1, 0, 1]).is_none());
    }

    #[test]
    fn a_tv_describes_itself() {
        let xml = r#"<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>TV &amp; co</friendlyName>
            <modelName>QE55</modelName><UDN>uuid:1</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/rc</controlURL></service>
            <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/av/control</controlURL></service></serviceList></device></root>"#;
        let ip = "192.168.1.7".parse().unwrap();
        let d = describe("http://192.168.1.7:9197/dmr", ip, xml).unwrap();
        assert_eq!((d.name.as_str(), d.at.port()), ("TV & co", 9197));
        let Kind::Dlna { transport, rendering, manager } = &d.kind else { panic!() };
        assert_eq!(transport.0, "http://192.168.1.7:9197/av/control");
        assert!(rendering.is_some() && manager.is_none());
        // Controls somewhere else than on the TV: no.
        assert!(describe("http://192.168.1.7:9197/dmr", ip, &xml.replace("/av/control", "http://example.com/x")).is_none());
        assert_eq!(location("HTTP/1.1 200 OK\r\nCache-Control: max-age=1800\r\nLocation: http://192.168.1.7:9197/dmr\r\n\r\n").as_deref(), Some("http://192.168.1.7:9197/dmr"));
    }
}
