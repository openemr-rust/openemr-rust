//! A registration's `jwks_uri` (`AC4.81`–`AC4.91`): reading its host from
//! any text MUST NOT panic, an address accepted as a host may be fetched,
//! and an IPv4 address is judged the same however it is carried.
#![no_main]

use std::net::{IpAddr, Ipv4Addr};

use libfuzzer_sys::fuzz_target;
use openemr_server::registration::{html_escape, jwks_uri_host, unsafe_address};

fuzz_target!(|text: &str| {
    if let Ok(host) = jwks_uri_host(text)
        && let Ok(ip) = host.parse::<IpAddr>()
    {
        assert_eq!(unsafe_address(ip), None);
    }
    let _ = html_escape(text);
    if let Some(bytes) = text.as_bytes().first_chunk::<16>() {
        let _ = unsafe_address(IpAddr::from(*bytes));
    }
    if let Some(bytes) = text.as_bytes().first_chunk::<4>() {
        let v4 = Ipv4Addr::from(*bytes);
        let judged = unsafe_address(IpAddr::V4(v4));
        let mapped = v4.to_ipv6_mapped();
        assert_eq!(unsafe_address(IpAddr::V6(mapped)), judged);
        let mut nat64 = mapped.segments();
        nat64[0] = 0x0064;
        nat64[1] = 0xff9b;
        nat64[5] = 0;
        assert_eq!(unsafe_address(IpAddr::from(nat64)), judged);
    }
});
