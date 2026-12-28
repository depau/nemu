//! A web page knows no network interfaces. The names are those of the crate `if-addrs`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub struct Ifv4Addr {
    pub ip: Ipv4Addr,
    pub netmask: Ipv4Addr,
    pub prefixlen: u8,
    pub broadcast: Option<Ipv4Addr>,
}

pub struct Ifv6Addr {
    pub ip: Ipv6Addr,
}

pub enum IfAddr {
    V4(Ifv4Addr),
    V6(Ifv6Addr),
}

pub struct Interface {
    pub name: String,
    pub addr: IfAddr,
    pub index: Option<u32>,
}

impl Interface {
    pub fn ip(&self) -> IpAddr {
        match &self.addr {
            IfAddr::V4(own) => own.ip.into(),
            IfAddr::V6(own) => own.ip.into(),
        }
    }

    pub fn is_oper_up(&self) -> bool {
        false
    }

    pub fn is_loopback(&self) -> bool {
        false
    }

    pub fn is_p2p(&self) -> bool {
        false
    }
}

pub fn get_if_addrs() -> std::io::Result<Vec<Interface>> {
    Ok(Vec::new())
}
