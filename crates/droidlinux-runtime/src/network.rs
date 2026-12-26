//! Host network discovery and publication into the Android sandbox.
//!
//! The Android session shares the host network namespace, so addresses and
//! interfaces are already the host's. The host daemon publishes a read-only
//! description of the host's current addresses, default routes, DNS servers and
//! search domains so the framework's network agent can register a network with
//! the same configuration instead of creating a separate guest NAT setup.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE_NAME: &str = "config.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostInterface {
    pub name: String,
    pub mtu: u32,
    pub up: bool,
    /// Addresses in CIDR notation, for example `192.168.3.254/24`.
    pub addresses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostRoute {
    /// Destination prefix in CIDR notation; `0.0.0.0/0` or `::/0` for a default route.
    pub destination: String,
    /// Next-hop address, or an empty string for directly connected routes.
    pub gateway: String,
    pub interface: String,
    pub metric: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostNetworkState {
    pub version: u32,
    pub interfaces: Vec<HostInterface>,
    pub routes: Vec<HostRoute>,
    pub dns_servers: Vec<String>,
    pub search_domains: Vec<String>,
}

impl Default for HostNetworkState {
    fn default() -> Self {
        Self {
            version: 1,
            interfaces: Vec::new(),
            routes: Vec::new(),
            dns_servers: Vec::new(),
            search_domains: Vec::new(),
        }
    }
}

#[derive(Debug)]
struct IfaceInfo {
    name: String,
    mtu: u32,
    up: bool,
    addresses: BTreeSet<(u32, String)>,
}

fn sockaddr_v4(addr: &libc::sockaddr_in) -> Ipv4Addr {
    let bytes = addr.sin_addr.s_addr.to_ne_bytes();
    if cfg!(target_endian = "big") {
        Ipv4Addr::new(bytes[3], bytes[2], bytes[1], bytes[0])
    } else {
        Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3])
    }
}

fn sockaddr_v6(addr: &libc::sockaddr_in6) -> Ipv6Addr {
    Ipv6Addr::from(addr.sin6_addr.s6_addr)
}

fn prefix_v4(mask: &libc::sockaddr_in) -> u32 {
    let bytes = mask.sin_addr.s_addr.to_ne_bytes();
    let n = if cfg!(target_endian = "big") {
        u32::from_ne_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    };
    n.count_ones()
}

fn prefix_v6(mask: &libc::sockaddr_in6) -> u32 {
    mask.sin6_addr.s6_addr.iter().map(|b| b.count_ones()).sum()
}

fn interface_mtu(name: &str) -> Option<u32> {
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return None;
    }
    let mut ifr = [0u8; 40];
    let bytes = name.as_bytes();
    if bytes.len() >= 16 {
        unsafe { libc::close(fd) };
        return None;
    }
    ifr[..bytes.len()].copy_from_slice(bytes);
    let rc = unsafe { libc::ioctl(fd, 0x8921, ifr.as_mut_ptr()) }; // SIOCGIFMTU
    unsafe { libc::close(fd) };
    if rc != 0 {
        return None;
    }
    Some(u32::from_ne_bytes([ifr[16], ifr[17], ifr[18], ifr[19]]))
}

fn interface_up(name: &str) -> Option<bool> {
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return None;
    }
    let mut ifr = [0u8; 40];
    let bytes = name.as_bytes();
    if bytes.len() >= 16 {
        unsafe { libc::close(fd) };
        return None;
    }
    ifr[..bytes.len()].copy_from_slice(bytes);
    let rc = unsafe { libc::ioctl(fd, 0x8913, ifr.as_mut_ptr()) }; // SIOCGIFFLAGS
    unsafe { libc::close(fd) };
    if rc != 0 {
        return None;
    }
    let flags = i16::from_ne_bytes([ifr[16], ifr[17]]) as u16;
    Some(flags & 0x1 != 0) // IFF_UP
}

fn read_interfaces() -> Result<Vec<HostInterface>, String> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(format!("getifaddrs: {}", std::io::Error::last_os_error()));
    }
    let mut map: std::collections::BTreeMap<String, IfaceInfo> = std::collections::BTreeMap::new();
    let mut cur = head;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_name.is_null() {
            continue;
        }
        let name = unsafe { CStr::from_ptr(ifa.ifa_name) }
            .to_string_lossy()
            .into_owned();
        if name == "lo" {
            continue;
        }
        let up = ifa.ifa_flags as u32 & 0x1 != 0; // IFF_UP
        if !up {
            continue;
        }
        if ifa.ifa_addr.is_null() || ifa.ifa_netmask.is_null() {
            continue;
        }
        let family = unsafe { (*ifa.ifa_addr).sa_family as libc::c_int };
        let entry = map.entry(name.clone()).or_insert_with(|| IfaceInfo {
            name: name.clone(),
            mtu: interface_mtu(&name).unwrap_or(0),
            up: interface_up(&name).unwrap_or(up),
            addresses: BTreeSet::new(),
        });
        match family {
            libc::AF_INET => {
                let addr = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let mask = unsafe { &*(ifa.ifa_netmask as *const libc::sockaddr_in) };
                let ip = sockaddr_v4(addr);
                let prefix = prefix_v4(mask);
                entry.addresses.insert((0, format!("{ip}/{prefix}")));
            }
            libc::AF_INET6 => {
                let addr = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in6) };
                let mask = unsafe { &*(ifa.ifa_netmask as *const libc::sockaddr_in6) };
                let ip = sockaddr_v6(addr);
                let prefix = prefix_v6(mask);
                entry.addresses.insert((1, format!("{ip}/{prefix}")));
            }
            _ => {}
        }
    }
    unsafe { libc::freeifaddrs(head) };
    Ok(map
        .into_values()
        .map(|info| HostInterface {
            name: info.name,
            mtu: info.mtu,
            up: info.up,
            addresses: info.addresses.into_iter().map(|(_, a)| a).collect(),
        })
        .collect())
}

fn parse_proc_route(text: &str) -> Vec<HostRoute> {
    let mut routes = Vec::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 8 {
            continue;
        }
        let iface = cols[0];
        if iface == "lo" {
            continue;
        }
        let dest = match u32::from_str_radix(cols[1], 16) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let gateway = match u32::from_str_radix(cols[2], 16) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let flags = match u32::from_str_radix(cols[3], 16) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let metric = cols[6].parse::<u32>().unwrap_or(0);
        let mask = match u32::from_str_radix(cols[7], 16) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if flags & 0x1 == 0 {
            continue;
        }
        let dest_bytes = if cfg!(target_endian = "little") {
            dest.to_le_bytes()
        } else {
            dest.to_be_bytes()
        };
        let mask_bytes = if cfg!(target_endian = "little") {
            mask.to_le_bytes()
        } else {
            mask.to_be_bytes()
        };
        // /proc/net/route stores addresses in host byte order as printed; on
        // little-endian systems the in-memory bytes are already network order.
        let (dest, mask) = if cfg!(target_endian = "little") {
            (dest_bytes, mask_bytes)
        } else {
            (dest.to_be_bytes(), mask.to_be_bytes())
        };
        let dest_ip = Ipv4Addr::new(dest[0], dest[1], dest[2], dest[3]);
        let prefix = u32::from_be_bytes(mask).count_ones();
        if !(dest_ip.is_unspecified() && prefix == 0) {
            continue;
        }
        let gw_ip = Ipv4Addr::new(
            gateway.to_ne_bytes()[0],
            gateway.to_ne_bytes()[1],
            gateway.to_ne_bytes()[2],
            gateway.to_ne_bytes()[3],
        );
        routes.push(HostRoute {
            destination: format!("{dest_ip}/{prefix}"),
            gateway: if flags & 0x2 != 0 {
                gw_ip.to_string()
            } else {
                String::new()
            },
            interface: iface.to_string(),
            metric,
        });
    }
    routes
}

fn parse_proc_ipv6_route(text: &str) -> Vec<HostRoute> {
    let mut routes = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let iface = cols[9];
        if iface == "lo" {
            continue;
        }
        let prefix = u32::from_str_radix(cols[1], 16).unwrap_or(99);
        if prefix != 0 || !cols[0].bytes().all(|b| b == b'0') {
            continue;
        }
        let decode_v6 = |hex: &str| -> Option<String> {
            if hex.len() != 32 {
                return None;
            }
            let mut octets = [0u8; 16];
            for i in 0..16 {
                octets[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
            }
            Some(Ipv6Addr::from(octets).to_string())
        };
        let gw = decode_v6(cols[4]).unwrap_or_else(|| "::".to_string());
        let metric = u32::from_str_radix(cols[5], 16).unwrap_or(0);
        let flags = u32::from_str_radix(cols[8], 16).unwrap_or(0);
        if flags & 0x1 == 0 {
            continue;
        }
        routes.push(HostRoute {
            destination: "::/0".to_string(),
            gateway: if gw == "::" { String::new() } else { gw },
            interface: iface.to_string(),
            metric,
        });
    }
    routes
}

fn parse_resolv_conf(text: &str) -> (Vec<String>, Vec<String>) {
    let mut dns = Vec::new();
    let mut domains = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("nameserver") => {
                if let Some(server) = parts.next() {
                    if server.parse::<std::net::IpAddr>().is_ok()
                        && !dns.iter().any(|d| d == server)
                    {
                        dns.push(server.to_string());
                    }
                }
            }
            Some("search") | Some("domain") => {
                for domain in parts {
                    if domain == "." || domain.is_empty() {
                        continue;
                    }
                    if !domains.iter().any(|d| d == domain) {
                        domains.push(domain.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    (dns, domains)
}

/// Read the host's current network configuration without modifying it.
pub fn read_host_network() -> Result<HostNetworkState, String> {
    let interfaces = read_interfaces()?;
    let mut routes = Vec::new();
    if let Ok(text) = fs::read_to_string("/proc/net/route") {
        routes.extend(parse_proc_route(&text));
    }
    if let Ok(text) = fs::read_to_string("/proc/net/ipv6_route") {
        routes.extend(parse_proc_ipv6_route(&text));
    }
    let resolv = fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let (mut dns_servers, mut search_domains) = parse_resolv_conf(&resolv);
    if dns_servers.is_empty() {
        if let Ok(text) = fs::read_to_string("/run/systemd/resolve/resolv.conf") {
            let (dns, domains) = parse_resolv_conf(&text);
            dns_servers = dns;
            if search_domains.is_empty() {
                search_domains = domains;
            }
        }
    }
    Ok(HostNetworkState {
        version: 1,
        interfaces,
        routes,
        dns_servers,
        search_domains,
    })
}

/// Publishes the host network description atomically. Unchanged updates are
/// skipped so the guest does not observe needless rewrites.
pub struct HostNetworkPublisher {
    dir: PathBuf,
    last_json: Option<String>,
}

impl HostNetworkPublisher {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            last_json: None,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(CONFIG_FILE_NAME)
    }

    pub fn refresh(&mut self) -> Result<bool, String> {
        let state = read_host_network()?;
        let json = serde_json::to_string_pretty(&state)
            .map_err(|e| format!("serialize host network: {e}"))?;
        if self.last_json.as_deref() == Some(json.as_str()) && self.path().exists() {
            return Ok(false);
        }
        fs::create_dir_all(&self.dir).map_err(|e| format!("mkdir {}: {e}", self.dir.display()))?;
        let tmp = self
            .dir
            .join(format!(".{CONFIG_FILE_NAME}.tmp.{}", std::process::id()));
        {
            let mut f = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o644)
                .open(&tmp)
                .map_err(|e| format!("open {}: {e}", tmp.display()))?;
            f.write_all(json.as_bytes())
                .map_err(|e| format!("write {}: {e}", tmp.display()))?;
            f.write_all(b"\n")
                .map_err(|e| format!("write {}: {e}", tmp.display()))?;
            f.sync_all().ok();
        }
        fs::rename(&tmp, self.path())
            .map_err(|e| format!("rename {}: {e}", self.path().display()))?;
        self.last_json = Some(json);
        Ok(true)
    }
}

/// Remove stale published configuration at daemon startup.
pub fn clear_published(dir: &Path) {
    let _ = fs::remove_file(dir.join(CONFIG_FILE_NAME));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ipv4_default_route() {
        let text = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
enp34s0\t00000000\t0103A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
enp34s0\t0003A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n";
        let routes = parse_proc_route(text);
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].destination, "0.0.0.0/0");
        assert_eq!(routes[0].gateway, "192.168.3.1");
        assert_eq!(routes[0].interface, "enp34s0");
        assert_eq!(routes[0].metric, 100);
    }

    #[test]
    fn parses_resolv_conf_servers_and_search() {
        let (dns, domains) = parse_resolv_conf(
            "# comment\nnameserver 127.0.0.53\noptions edns0\nsearch lan example.test .\n",
        );
        assert_eq!(dns, vec!["127.0.0.53"]);
        assert_eq!(domains, vec!["lan", "example.test"]);
    }

    #[test]
    fn reads_host_network_state() {
        let state = read_host_network().expect("host network readable");
        assert_eq!(state.version, 1);
        assert!(!state.interfaces.is_empty());
        assert!(!state.dns_servers.is_empty());
    }
}
