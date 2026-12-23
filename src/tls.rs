//! HTTPS sur le réseau local, pour installer la télécommande comme application sur Android.
//! Une autorité de certification propre à cette machine est créée une fois (data/tls/ca.*) ;
//! le téléphone l'installe une fois. Le certificat du serveur est refait à chaque démarrage
//! pour couvrir les adresses IP du moment (l'autorité ne change pas, le téléphone reste confiant).
//!
//! Pourquoi : Chrome Android n'installe une PWA (icône sur l'écran d'accueil, plein écran) que
//! depuis une origine sécurisée. Un certificat auto-signé simple serait refusé ; une autorité
//! installée une fois par l'utilisateur (fichier servi par `/lumidmx-ca.crt`) règle le problème
//! sans dépendre d'Internet ni d'un nom de domaine.

use rcgen::{BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, SanType};
use std::fs;
use std::net::IpAddr;
use std::path::Path;
use time::{Duration, OffsetDateTime};

/// Résultat de `prepare` : de quoi configurer rustls et proposer l'autorité au téléphone.
pub struct TlsFiles {
    /// Certificat serveur (PEM), signé par l'autorité locale.
    pub cert_pem: String,
    /// Clé privée du certificat serveur (PEM), régénérée à chaque démarrage, jamais écrite sur disque.
    pub key_pem: String,
    /// Autorité au format DER (fichier .crt à installer sur le téléphone).
    pub ca_der: Vec<u8>,
    #[allow(dead_code)] // utilisé par les tests (vérification de la chaîne)
    pub cert_der: Vec<u8>,
}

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

/// Autorité locale : relue depuis `ca.key` / `ca.crt` si elle existe, sinon créée (valable 10 ans).
/// Contrainte `pathlen 0` : elle ne peut signer que des certificats finaux, pas d'autre autorité.
fn ca(dir: &Path) -> Result<(CertificateParams, KeyPair, Vec<u8>), String> {
    let key_path = dir.join("ca.key");
    let crt_path = dir.join("ca.crt");
    let params = || {
        let mut p = CertificateParams::default();
        p.distinguished_name.push(DnType::CommonName, "LumiDMX autorité locale");
        p.distinguished_name.push(DnType::OrganizationName, "LumiDMX");
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
        p.not_before = OffsetDateTime::now_utc() - Duration::days(1);
        p.not_after = OffsetDateTime::now_utc() + Duration::days(3650);
        p
    };
    if let (Ok(key_pem), Ok(der)) = (fs::read_to_string(&key_path), fs::read(&crt_path)) {
        let key = KeyPair::from_pem(&key_pem).map_err(|e| e.to_string())?;
        // Même nom et même clé que l'autorité installée : les certificats signés restent reconnus.
        return Ok((params(), key, der));
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let cert = params().self_signed(&key).map_err(|e| e.to_string())?;
    let der = cert.der().to_vec();
    fs::write(&key_path, key.serialize_pem()).map_err(|e| e.to_string())?;
    fs::write(&crt_path, &der).map_err(|e| e.to_string())?;
    tracing::info!("autorité de certification locale créée : {}", crt_path.display());
    Ok((params(), key, der))
}

/// Autorité (créée au besoin) et certificat serveur pour localhost, le nom de la machine et ses IP.
pub fn prepare(dir: &Path, ips: &[IpAddr]) -> Result<TlsFiles, String> {
    let (ca_params, ca_key, ca_der) = ca(dir)?;
    let issuer = ca_params.self_signed(&ca_key).map_err(|e| e.to_string())?;
    let mut p = CertificateParams::default();
    p.distinguished_name.push(DnType::CommonName, "LumiDMX");
    let mut sans = vec![SanType::DnsName("localhost".try_into().map_err(|_| "nom invalide")?)];
    if let Ok(h) = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")) {
        if let Ok(n) = h.to_lowercase().try_into() {
            sans.push(SanType::DnsName(n));
        }
    }
    // Le navigateur vérifie que l'adresse tapée (souvent l'IP) figure dans les noms alternatifs.
    sans.push(SanType::IpAddress("127.0.0.1".parse().unwrap()));
    sans.extend(ips.iter().map(|ip| SanType::IpAddress(*ip)));
    p.subject_alt_names = sans;
    p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
    p.not_before = OffsetDateTime::now_utc() - Duration::days(1);
    // 397 jours : durée maximale acceptée par les navigateurs pour un certificat serveur.
    p.not_after = OffsetDateTime::now_utc() + Duration::days(397);
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let cert = p.signed_by(&key, &issuer, &ca_key).map_err(|e| e.to_string())?;
    Ok(TlsFiles { cert_pem: cert.pem(), key_pem: key.serialize_pem(), ca_der, cert_der: cert.der().to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::client::danger::ServerCertVerifier;
    use rustls::client::WebPkiServerVerifier;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::RootCertStore;
    use std::sync::Arc;

    /// Le certificat serveur est reconnu par un client qui fait confiance à l'autorité locale,
    /// et l'autorité reste la même d'un démarrage à l'autre.
    #[test]
    fn chain_is_trusted() {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let dir = std::env::temp_dir().join(format!("lumidmx-tls-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let ip: IpAddr = "192.168.0.100".parse().unwrap();
        let a = prepare(&dir, &[ip]).unwrap();
        let b = prepare(&dir, &[ip]).unwrap();
        assert_eq!(a.ca_der, b.ca_der);
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(a.ca_der.clone())).unwrap();
        let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider).build().unwrap();
        for files in [&a, &b] {
            let ee = CertificateDer::from(files.cert_der.clone());
            verifier.verify_server_cert(&ee, &[], &ServerName::from(ip), &[], UnixTime::now()).unwrap();
            let other: IpAddr = "10.0.0.9".parse().unwrap();
            assert!(verifier.verify_server_cert(&ee, &[], &ServerName::from(other), &[], UnixTime::now()).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
