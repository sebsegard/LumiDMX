//! Adresses réseau de la machine (QR codes, certificat HTTPS, recherche des nœuds Art-Net).

use std::net::IpAddr;

/// Adresses IPv4 des interfaces réseau (hors boucle locale).
pub fn local_ips() -> Vec<IpAddr> {
    let mut ips: Vec<IpAddr> = local_ip_address::list_afinet_netifas()
        .map(|l| {
            l.into_iter()
                .map(|(_, ip)| ip)
                // Ni boucle locale, ni adresses « lien local » (169.254.x, interfaces sans réseau).
                .filter(|ip| matches!(ip, IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local()))
                .collect()
        })
        .unwrap_or_default();
    ips.sort();
    ips.dedup();
    // Adresse de la route par défaut en premier (celle du Wi-Fi en général).
    if let Ok(main) = local_ip_address::local_ip() {
        if let Some(i) = ips.iter().position(|ip| *ip == main) {
            ips.swap(0, i);
        }
    }
    ips
}
