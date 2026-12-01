//! Async DNS resolution for outbound URL SSRF address policy (`crates/net/src/dns.rs`).
//!
//! Uses `tokio::net::lookup_host` by default. When `NOEXP_DNS_SERVER=<ip:port>` is set,
//! sends real RFC 1035 UDP DNS A/AAAA queries to that server so local/offline tests and
//! benchmarks can exercise full DNS resolution over real loopback sockets deterministically.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;

const DNS_RESOLVE_TIMEOUT_SECS: u64 = 5;
const DNS_TYPE_A: u16 = 1;
const DNS_TYPE_AAAA: u16 = 28;
const DNS_CLASS_IN: u16 = 1;
const DNS_MAX_UDP_PACKET_BYTES: usize = 512;

/// Resolves all IPv4/IPv6 addresses for `host` (with a bounded timeout).
pub async fn resolve_host_ips(host: &str, port: u16) -> Result<Vec<IpAddr>, String> {
    let custom_server = match std::env::var("NOEXP_DNS_SERVER") {
        Ok(raw) => {
            let trimmed = raw.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("NOEXP_DNS_SERVER is not valid UTF-8".to_string());
        }
    };

    if let Some(server_raw) = custom_server {
        let server_addr: SocketAddr = server_raw.parse().map_err(|err| {
            format!("Invalid NOEXP_DNS_SERVER socket address '{server_raw}': {err}")
        })?;
        return query_udp_dns_server(server_addr, host).await;
    }

    let timeout = Duration::from_secs(DNS_RESOLVE_TIMEOUT_SECS);
    let lookup_res = tokio::time::timeout(timeout, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| format!("DNS lookup timed out after {DNS_RESOLVE_TIMEOUT_SECS}s"))?
        .map_err(|err| format!("OS DNS lookup failed: {err}"))?;

    let mut ips: Vec<IpAddr> = Vec::new();
    for sock in lookup_res {
        let ip = sock.ip();
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    Ok(ips)
}

async fn query_udp_dns_server(server: SocketAddr, host: &str) -> Result<Vec<IpAddr>, String> {
    let bind_addr = match server {
        SocketAddr::V4(_) => "127.0.0.1:0",
        SocketAddr::V6(_) => "[::1]:0",
    };
    let socket = UdpSocket::bind(bind_addr)
        .await
        .map_err(|err| format!("Failed to bind UDP socket for DNS query: {err}"))?;

    let mut ips: Vec<IpAddr> = Vec::new();
    for (tx_id, qtype) in [(0x4e58_u16, DNS_TYPE_A), (0x4e59_u16, DNS_TYPE_AAAA)] {
        let packet = build_dns_query(tx_id, host, qtype)?;
        socket
            .send_to(&packet, server)
            .await
            .map_err(|err| format!("Failed to send UDP DNS query to {server}: {err}"))?;

        let mut buf = [0u8; DNS_MAX_UDP_PACKET_BYTES];
        let timeout = Duration::from_secs(DNS_RESOLVE_TIMEOUT_SECS);
        let (len, _) = tokio::time::timeout(timeout, socket.recv_from(&mut buf))
            .await
            .map_err(|_| {
                format!("DNS server {server} timed out after {DNS_RESOLVE_TIMEOUT_SECS}s")
            })?
            .map_err(|err| format!("Failed to receive UDP DNS response from {server}: {err}"))?;

        for ip in parse_dns_response_ips(&buf[..len], tx_id)? {
            if !ips.contains(&ip) {
                ips.push(ip);
            }
        }
    }
    Ok(ips)
}

fn build_dns_query(tx_id: u16, host: &str, qtype: u16) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&tx_id.to_be_bytes());
    out.extend_from_slice(&[0x01, 0x00]); // Standard query, RD=1
    out.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    out.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    out.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    out.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT

    let trimmed = host.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return Err("DNS query host cannot be empty".to_string());
    }
    for label in trimmed.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return Err(format!("Invalid DNS label '{label}' in host '{host}'"));
        }
        out.push(bytes.len() as u8);
        out.extend_from_slice(bytes);
    }
    out.push(0); // Root label terminator
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    Ok(out)
}

fn skip_dns_name(packet: &[u8], mut offset: usize) -> Result<usize, String> {
    let mut jumps = 0usize;
    loop {
        let Some(&len_byte) = packet.get(offset) else {
            return Err("Truncated DNS name".to_string());
        };
        if len_byte == 0 {
            return Ok(offset + 1);
        }
        if (len_byte & 0xc0) == 0xc0 {
            if offset + 2 > packet.len() {
                return Err("Truncated DNS compression pointer".to_string());
            }
            return Ok(offset + 2);
        }
        let label_len = usize::from(len_byte);
        offset += 1 + label_len;
        if offset > packet.len() {
            return Err("DNS label exceeds packet bounds".to_string());
        }
        jumps += 1;
        if jumps > 128 {
            return Err("DNS name exceeded maximum label count".to_string());
        }
    }
}

fn parse_dns_response_ips(packet: &[u8], expected_tx_id: u16) -> Result<Vec<IpAddr>, String> {
    if packet.len() < 12 {
        return Err("DNS response shorter than 12-byte header".to_string());
    }
    let tx_id = u16::from_be_bytes([packet[0], packet[1]]);
    if tx_id != expected_tx_id {
        return Err(format!(
            "DNS response transaction ID mismatch (expected {expected_tx_id}, got {tx_id})"
        ));
    }
    let rcode = packet[3] & 0x0f;
    if rcode != 0 && rcode != 3 {
        return Err(format!("DNS server returned error RCODE {rcode}"));
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    let ancount = u16::from_be_bytes([packet[6], packet[7]]);

    let mut offset = 12usize;
    for _ in 0..qdcount {
        offset = skip_dns_name(packet, offset)?;
        if offset + 4 > packet.len() {
            return Err("Truncated DNS question section".to_string());
        }
        offset += 4;
    }

    let mut ips = Vec::new();
    for _ in 0..ancount {
        offset = skip_dns_name(packet, offset)?;
        if offset + 10 > packet.len() {
            return Err("Truncated DNS answer header".to_string());
        }
        let rtype = u16::from_be_bytes([packet[offset], packet[offset + 1]]);
        let rdlength = usize::from(u16::from_be_bytes([packet[offset + 8], packet[offset + 9]]));
        offset += 10;
        if offset + rdlength > packet.len() {
            return Err("Truncated DNS answer RDATA".to_string());
        }
        let rdata = &packet[offset..offset + rdlength];
        offset += rdlength;

        if rtype == DNS_TYPE_A && rdlength == 4 {
            ips.push(IpAddr::V4(Ipv4Addr::new(
                rdata[0], rdata[1], rdata[2], rdata[3],
            )));
        } else if rtype == DNS_TYPE_AAAA && rdlength == 16 {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(rdata);
            ips.push(IpAddr::V6(Ipv6Addr::from(octets)));
        }
    }
    Ok(ips)
}
