#![forbid(unsafe_code)]

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};

use crate::discovery::{is_globally_routable, subnet_key, SubnetKey};
use crate::NetworkError;

pub const DEFAULT_MAX_INBOUND_PER_IP: usize = 2;
pub const DEFAULT_MAX_INBOUND_PER_SUBNET: usize = 3;

/// Infers this node's external NAT IP only when multiple distinct /16 subnets agree.
pub struct ExternalAddressConsensus {
    min_distinct_subnets: usize,
    reports: HashMap<SubnetKey, IpAddr>,
}

impl ExternalAddressConsensus {
    pub fn new(min_distinct_subnets: usize) -> Self {
        Self {
            min_distinct_subnets: min_distinct_subnets.max(1),
            reports: HashMap::new(),
        }
    }

    pub fn record_peer_report(&mut self, reporter_ip: IpAddr, observed_external_ip: IpAddr) {
        if !is_globally_routable(observed_external_ip) {
            return;
        }
        // Only one vote per /16 reporter subnet prevents single-attacker IP spoofing
        let reporter_subnet = subnet_key(reporter_ip);
        self.reports.insert(reporter_subnet, observed_external_ip);
    }

    pub fn resolved_external_ip(&self) -> Option<IpAddr> {
        let mut tallies: HashMap<IpAddr, usize> = HashMap::new();
        for &ip in self.reports.values() {
            *tallies.entry(ip).or_insert(0) += 1;
        }
        tallies
            .into_iter()
            .filter(|(_, votes)| *votes >= self.min_distinct_subnets)
            .max_by_key(|(_, votes)| *votes)
            .map(|(ip, _)| ip)
    }
}

#[derive(Debug, Clone, Copy)]
struct InboundSlotInfo {
    authenticated: bool,
    connected_seq: u64,
    last_activity_seq: u64,
}

/// Strict inbound/outbound connection slot manager with eclipse-resistant anchor, per-IP,
/// per-subnet (/16 IPv4, /32 IPv6), and idle/unauthenticated eviction defenses.
pub struct ConnectionSlotManager {
    max_outbound: usize,
    max_inbound: usize,
    max_inbound_per_ip: usize,
    max_inbound_per_subnet: usize,
    seq: u64,
    outbound: HashSet<SocketAddr>,
    inbound: HashMap<SocketAddr, InboundSlotInfo>,
    anchors: HashSet<SocketAddr>,
}

impl ConnectionSlotManager {
    pub fn mainnet_default() -> Self {
        Self::with_caps(
            8,
            42,
            DEFAULT_MAX_INBOUND_PER_IP,
            DEFAULT_MAX_INBOUND_PER_SUBNET,
        )
    }

    pub fn new(max_outbound: usize, max_inbound: usize) -> Self {
        Self::with_caps(
            max_outbound,
            max_inbound,
            DEFAULT_MAX_INBOUND_PER_IP,
            DEFAULT_MAX_INBOUND_PER_SUBNET,
        )
    }

    pub fn with_caps(
        max_outbound: usize,
        max_inbound: usize,
        max_inbound_per_ip: usize,
        max_inbound_per_subnet: usize,
    ) -> Self {
        Self {
            max_outbound,
            max_inbound,
            max_inbound_per_ip: max_inbound_per_ip.max(1),
            max_inbound_per_subnet: max_inbound_per_subnet.max(1),
            seq: 0,
            outbound: HashSet::new(),
            inbound: HashMap::new(),
            anchors: HashSet::new(),
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.seq = self.seq.saturating_add(1);
        self.seq
    }

    pub fn can_add_outbound(&self, addr: &SocketAddr) -> Result<(), NetworkError> {
        if self.outbound.contains(addr) || self.outbound.len() < self.max_outbound {
            Ok(())
        } else {
            Err(NetworkError::SlotLimitReached)
        }
    }

    pub fn add_outbound(&mut self, addr: SocketAddr, is_anchor: bool) -> Result<(), NetworkError> {
        if self.outbound.contains(&addr) {
            return Ok(());
        }
        if self.outbound.len() >= self.max_outbound {
            return Err(NetworkError::SlotLimitReached);
        }
        self.outbound.insert(addr);
        if is_anchor {
            self.anchors.insert(addr);
        }
        Ok(())
    }

    pub fn add_inbound(&mut self, addr: SocketAddr) -> Result<(), NetworkError> {
        self.add_inbound_evicting(addr).map(|_| ())
    }

    /// Registers an inbound peer while enforcing per-IP (2) and per-subnet (3) caps.
    /// When all inbound slots are full, evicts the highest-priority victim (unauthenticated
    /// or multi-IP/multi-subnet or most-idle peer) instead of dropping new distinct peers.
    pub fn add_inbound_evicting(&mut self, addr: SocketAddr) -> Result<Option<SocketAddr>, NetworkError> {
        if self.inbound.contains_key(&addr) {
            return Ok(None);
        }
        if self.max_inbound == 0 {
            return Err(NetworkError::SlotLimitReached);
        }

        let target_ip = addr.ip();
        let target_subnet = subnet_key(target_ip);
        let mut ip_count = 0usize;
        let mut subnet_count = 0usize;
        for existing in self.inbound.keys() {
            if existing.ip() == target_ip {
                ip_count += 1;
            }
            if subnet_key(existing.ip()) == target_subnet {
                subnet_count += 1;
            }
        }

        if ip_count >= self.max_inbound_per_ip {
            return Err(NetworkError::SlotLimitReached);
        }
        if subnet_count >= self.max_inbound_per_subnet {
            return Err(NetworkError::SubnetCapExceeded);
        }

        let evicted = if self.inbound.len() >= self.max_inbound {
            let victim = self
                .select_inbound_eviction_victim()
                .ok_or(NetworkError::SlotLimitReached)?;
            self.inbound.remove(&victim);
            Some(victim)
        } else {
            None
        };

        let now_seq = self.next_seq();
        self.inbound.insert(
            addr,
            InboundSlotInfo {
                authenticated: false,
                connected_seq: now_seq,
                last_activity_seq: now_seq,
            },
        );
        Ok(evicted)
    }

    fn select_inbound_eviction_victim(&self) -> Option<SocketAddr> {
        let mut ip_counts: HashMap<IpAddr, usize> = HashMap::new();
        let mut subnet_counts: HashMap<SubnetKey, usize> = HashMap::new();
        for addr in self.inbound.keys() {
            *ip_counts.entry(addr.ip()).or_insert(0) += 1;
            *subnet_counts.entry(subnet_key(addr.ip())).or_insert(0) += 1;
        }

        self.inbound
            .iter()
            .max_by_key(|(addr, info)| {
                let multi_ip = ip_counts.get(&addr.ip()).copied().unwrap_or(0) > 1;
                let multi_subnet = subnet_counts
                    .get(&subnet_key(addr.ip()))
                    .copied()
                    .unwrap_or(0)
                    > 1;
                // Evict order (highest key first):
                // 1. Unauthenticated peers (or multi-IP/multi-subnet concentrated peers)
                // 2. Concentrated IP / subnet slots
                // 3. Most idle (smallest last_activity_seq)
                // 4. Newest connection among equally idle unauthenticated peers
                (
                    !info.authenticated,
                    multi_ip,
                    multi_subnet,
                    Reverse(info.last_activity_seq),
                    info.connected_seq,
                )
            })
            .map(|(addr, _)| *addr)
    }

    pub fn mark_inbound_authenticated(&mut self, addr: &SocketAddr) {
        let now_seq = self.next_seq();
        if let Some(info) = self.inbound.get_mut(addr) {
            info.authenticated = true;
            info.last_activity_seq = now_seq;
        }
    }

    pub fn touch_inbound_activity(&mut self, addr: &SocketAddr) {
        let now_seq = self.next_seq();
        if let Some(info) = self.inbound.get_mut(addr) {
            info.last_activity_seq = now_seq;
        }
    }

    pub fn is_inbound_connected(&self, addr: &SocketAddr) -> bool {
        self.inbound.contains_key(addr)
    }

    pub fn is_outbound_connected(&self, addr: &SocketAddr) -> bool {
        self.outbound.contains(addr)
    }

    pub fn inbound_count(&self) -> usize {
        self.inbound.len()
    }

    pub fn outbound_count(&self) -> usize {
        self.outbound.len()
    }

    pub fn disconnect(&mut self, addr: &SocketAddr) {
        self.outbound.remove(addr);
        self.inbound.remove(addr);
        self.anchors.remove(addr);
    }

    pub fn total_connected(&self) -> usize {
        self.outbound.len() + self.inbound.len()
    }

    pub fn anchor_count(&self) -> usize {
        self.anchors.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn test_inbound_per_ip_and_subnet_caps_with_eviction() {
        let mut slots = ConnectionSlotManager::new(4, 3);

        // Same IP: max 2 allowed, 3rd rejected
        let ip1_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(20, 10, 1, 5)), 1001);
        let ip1_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(20, 10, 1, 5)), 1002);
        let ip1_c = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(20, 10, 1, 5)), 1003);
        assert_eq!(slots.add_inbound(ip1_a), Ok(()));
        assert_eq!(slots.add_inbound(ip1_b), Ok(()));
        assert_eq!(slots.add_inbound(ip1_c), Err(NetworkError::SlotLimitReached));

        // Same /16 IPv4 subnet (20.10.x.x): max 3 allowed, 4th rejected with SubnetCapExceeded
        let mut subnet_slots = ConnectionSlotManager::new(4, 8);
        let s1 = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(20, 10, 1, 1)), 19333);
        let s2 = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(20, 10, 2, 2)), 19333);
        let s3 = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(20, 10, 3, 3)), 19333);
        let s4 = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(20, 10, 4, 4)), 19333);
        assert_eq!(subnet_slots.add_inbound(s1), Ok(()));
        assert_eq!(subnet_slots.add_inbound(s2), Ok(()));
        assert_eq!(subnet_slots.add_inbound(s3), Ok(()));
        assert_eq!(subnet_slots.add_inbound(s4), Err(NetworkError::SubnetCapExceeded));

        // Same /32 IPv6 subnet (2001:db8::/32): max 3 allowed, 4th returns SubnetCapExceeded
        let v6_1 = SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0x0db8, 0, 1, 0, 0, 0, 1)), 19333);
        let v6_2 = SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0x0db8, 0, 2, 0, 0, 0, 1)), 19333);
        let v6_3 = SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0x0db8, 0, 3, 0, 0, 0, 1)), 19333);
        let v6_4 = SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0x2001, 0x0db8, 0, 4, 0, 0, 0, 1)), 19333);
        assert_eq!(subnet_slots.add_inbound(v6_1), Ok(()));
        assert_eq!(subnet_slots.add_inbound(v6_2), Ok(()));
        assert_eq!(subnet_slots.add_inbound(v6_3), Ok(()));
        assert_eq!(subnet_slots.add_inbound(v6_4), Err(NetworkError::SubnetCapExceeded));

        // Eviction when inbound slots are full:
        // Authenticated distinct peer `auth_peer` must survive while idle/multi-subnet unauthenticated peer is evicted.
        let mut evict_slots = ConnectionSlotManager::new(4, 3);
        let auth_peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(44, 1, 1, 1)), 19333);
        let flood_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(55, 1, 1, 1)), 2001);
        let flood_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(55, 1, 1, 1)), 2002);
        assert_eq!(evict_slots.add_inbound(auth_peer), Ok(()));
        evict_slots.mark_inbound_authenticated(&auth_peer);
        assert_eq!(evict_slots.add_inbound(flood_a), Ok(()));
        assert_eq!(evict_slots.add_inbound(flood_b), Ok(()));
        assert_eq!(evict_slots.inbound_count(), 3);

        let distinct_peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(66, 2, 3, 4)), 19333);
        let evicted = evict_slots.add_inbound_evicting(distinct_peer).unwrap();
        assert!(evicted == Some(flood_a) || evicted == Some(flood_b));
        assert!(evict_slots.is_inbound_connected(&auth_peer));
        assert!(evict_slots.is_inbound_connected(&distinct_peer));
        assert_eq!(evict_slots.inbound_count(), 3);
    }
}
