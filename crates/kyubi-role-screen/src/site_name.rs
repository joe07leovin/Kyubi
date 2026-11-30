//! The site's name (`kyubi first-run site-name <host name>`): security keys sign only for a
//! host name over https, never for an IP address, so the front door needs a name and a
//! certificate for it. Made on this computer, offline: the site's own certificate authority,
//! which may issue only for the site's name (a critical name constraint) and whose private key
//! is dropped as soon as it has issued the front door's certificate, the front door settings
//! turned to https, and the name the screens and the first approval policy sign for
//! (`site-name.toml`). A computer that trusts the authority therefore trusts it for this name
//! alone, and nothing can issue another certificate under it later. Running the command again
//! makes a new authority and says so: each computer then trusts the new one in place of the
//! old. Nothing here reaches the internet.
use crate::front_door::approvals::SITE_FILE;
use anyhow::{Context as _, anyhow};
use kyubi_security::approval::webauthn::Site;
use kyubi_security::issue::{FlagSet, Identity, KeyUsages, Request};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Where an earlier build kept the site authority's private key: removed when the site is
/// named, so no authority key is left on this computer.
const AUTHORITY_KEY: &str = "site_authority_key";
/// The store's name for the front door's private key.
const DOOR_KEY: &str = "front_door_tls_key";
/// TLS server authentication.
const SERVER_AUTH: &str = "1.3.6.1.5.5.7.3.1";
const SHIPPED: &str = include_str!("../../../config/site-certificate.toml");

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    key_bits: usize,
    authority_days: u64,
    certificate_days: u64,
}

fn beside(config: &Path, name: &str) -> PathBuf {
    crate::front_door::beside(config, name)
}

fn policy(config: &Path) -> anyhow::Result<Policy> {
    let path = beside(config, "site-certificate.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| SHIPPED.into());
    toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
}

/// The site for `hostname` on the front door's port.
pub(crate) fn site(hostname: &str, port: u16) -> Result<Site, String> {
    let hostname = hostname.trim().to_ascii_lowercase();
    let origin = if port == 443 {
        format!("https://{hostname}")
    } else {
        format!("https://{hostname}:{port}")
    };
    let site = Site { hostname, origin };
    site.validate()?;
    Ok(site)
}

fn days(n: u64) -> Duration {
    Duration::from_secs(n.saturating_mul(86_400))
}

/// What was made, for the person to act on.
pub(crate) struct Made {
    /// The site.
    pub(crate) site: Site,
    /// The authority's certificate each computer trusts.
    pub(crate) authority: PathBuf,
    /// Its SHA-256 fingerprint, to compare on each computer.
    pub(crate) fingerprint: String,
}

/// A new site authority for `site`: it may issue only for the site's name, and lives only as
/// long as the caller holds it (its private key is never written anywhere).
fn authority(site: &Site, policy: &Policy, now: SystemTime) -> anyhow::Result<Identity> {
    let subject = format!("CN=Kyubi site authority {}", site.hostname);
    Identity::issue_authority(
        &Request {
            subject: &subject,
            not_before: now - days(1),
            not_after: now + days(policy.authority_days),
            serial: 0,
            ca: true,
            key_usage: FlagSet::from(KeyUsages::KeyCertSign) | KeyUsages::CRLSign,
            extended: &[],
            dns: &[],
            ips: &[],
            uris: &[],
        },
        policy.key_bits,
        // The site's name is never an IP address, so no address is permitted.
        &[site.hostname.as_str()],
    )
    .map_err(|e| anyhow!("cannot make the site authority: {e}"))
}

/// Name the site `hostname`: a new authority, the front door's certificate, https settings,
/// and `site-name.toml`; the authority's private key is dropped when this returns.
///
/// # Errors
/// An IP address or a name that is not a host name; no front door settings yet; the secret
/// store or the files cannot be written.
pub(crate) fn name_site(config: &Path, hostname: &str) -> anyhow::Result<Made> {
    let door = beside(config, "front-door.toml");
    let mut settings = crate::front_door::door_settings(config)?.ok_or_else(|| {
        anyhow!(
            "{} is missing: run `kyubi first-run prepare` first",
            door.display()
        )
    })?;
    let site = site(hostname, settings.bind.port()).map_err(|e| anyhow!(e))?;
    let policy = policy(config)?;
    let state = kyubi_collector::state::dir(config);
    let folder = state.join("site-authority");
    std::fs::create_dir_all(&folder)
        .with_context(|| format!("cannot make {}", folder.display()))?;
    let store = kyubi_base::secrets::store(config).context("the local secret store")?;
    let authority_file = folder.join("authority.pem");
    let now = SystemTime::now();
    let authority = authority(&site, &policy, now)?;
    // No authority key stays on this computer, not even one an earlier build kept.
    store
        .remove(AUTHORITY_KEY)
        .map_err(|e| anyhow!("cannot remove the old authority's key: {e}"))?;
    kyubi_fs::save(&authority_file, authority.certificate_pem()?.as_bytes())?;
    let subject = format!("CN={}", site.hostname);
    let door_identity = Identity::issue(
        &Request {
            subject: &subject,
            not_before: now - days(1),
            not_after: now + days(policy.certificate_days),
            serial: 0,
            ca: false,
            key_usage: FlagSet::from(KeyUsages::DigitalSignature) | KeyUsages::KeyEncipherment,
            extended: &[SERVER_AUTH],
            dns: &[site.hostname.as_str()],
            ips: &[],
            uris: &[],
        },
        policy.key_bits,
        Some(&authority),
    )
    .map_err(|e| anyhow!("cannot make the front door's certificate: {e}"))?;
    store
        .put(DOOR_KEY, &door_identity.private_key_pem()?)
        .map_err(|e| anyhow!("cannot keep the front door's key: {e}"))?;
    let chain = folder.join("front-door.pem");
    kyubi_fs::save(
        &chain,
        format!(
            "{}{}",
            door_identity.certificate_pem()?,
            authority.certificate_pem()?
        )
        .as_bytes(),
    )?;
    settings.tls = Some(kyubi_front_door::settings::Tls {
        client_ca: settings.tls.and_then(|t| t.client_ca),
        certificate: chain,
        private_key_reference: format!("{}:{DOOR_KEY}", kyubi_engine_api::SECRET_SCHEME),
    });
    settings
        .validate()
        .map_err(|e| anyhow!("the front door settings with https: {e}"))?;
    kyubi_collector::files::save(
        &door,
        format!(
            "# The web front door. https on the site's name, written by `kyubi first-run site-name`.\n{}",
            toml::to_string(&settings)?
        )
        .as_bytes(),
    )?;
    kyubi_collector::files::save(
        &beside(config, SITE_FILE),
        toml::to_string(&site)?.as_bytes(),
    )?;
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(authority.certificate_der());
    let fingerprint = digest
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    Ok(Made {
        site,
        authority: authority_file,
        fingerprint,
    })
}

/// What the person reads after naming the site.
pub(crate) fn said(made: &Made) -> String {
    let nl = if cfg!(windows) { "\r\n" } else { "\n" };
    let a = made.authority.display();
    [
        format!("Site name: {}", made.site.hostname),
        format!("Open Kyubi at: {}/", made.site.origin),
        format!("Site authority (new): {a}"),
        format!("Its fingerprint (SHA-256): {}", made.fingerprint),
        format!(
            "It issues for {} only, and its key was not kept: running this again makes a new one.",
            made.site.hostname
        ),
        String::new(),
        "Restart Kyubi, then on each computer that opens it:".into(),
        format!(
            "  1. Make {} reach this computer (the site's DNS, or a line in the hosts file).",
            made.site.hostname
        ),
        "  2. Remove an earlier \"Kyubi site authority\" it trusts, if any, then trust this one,".into(),
        "     comparing the fingerprint:".into(),
        format!("     Windows:  certutil -addstore -f Root \"{a}\""),
        format!(
            "     macOS:    sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain \"{a}\""
        ),
        format!(
            "     Linux:    sudo cp \"{a}\" /usr/local/share/ca-certificates/kyubi-site.crt && sudo update-ca-certificates"
        ),
        format!(
            "  3. Open {}/ by its name (never by an IP address: security keys sign only for the name).",
            made.site.origin
        ),
    ]
    .join(nl)
        + nl
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use x509_cert::der::{DecodePem as _, Encode as _};
    use x509_cert::ext::pkix::NameConstraints;
    use x509_cert::ext::pkix::name::GeneralName;

    /// The DNS names an authority certificate (PEM) may issue for, and whether that is critical.
    fn permitted(path: &Path) -> (Vec<String>, bool) {
        let cert = x509_cert::Certificate::from_pem(std::fs::read(path).unwrap()).unwrap();
        assert!(!cert.to_der().unwrap().is_empty());
        let (critical, constraints) = cert
            .tbs_certificate()
            .get_extension::<NameConstraints>()
            .unwrap()
            .expect("the authority names what it may issue for");
        assert!(constraints.excluded_subtrees.is_none());
        let names = constraints
            .permitted_subtrees
            .unwrap()
            .into_iter()
            .map(|t| match t.base {
                GeneralName::DnsName(name) => name.to_string(),
                other => panic!("only DNS names are permitted: {other:?}"),
            })
            .collect();
        (names, critical)
    }

    /// A box with the front door turned on, its certificate settings small for a test.
    fn prepared() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let door = include_str!("../../../config/front-door.toml")
            .replace("enabled = false", "enabled = true");
        std::fs::write(dir.path().join("front-door.toml"), door).unwrap();
        std::fs::write(
            dir.path().join("site-certificate.toml"),
            "key_bits = 2048\nauthority_days = 30\ncertificate_days = 30\n",
        )
        .unwrap();
        let config = dir.path().join("kyubi.toml");
        (dir, config)
    }

    /// Hole 63 review: the site authority issues for the site's name only, its private key is
    /// never kept (not even one an earlier build left), and naming the site again makes a new
    /// authority and says so.
    #[test]
    fn the_site_authority_issues_for_the_site_only_and_its_key_is_not_kept() {
        let (_dir, config) = prepared();
        let store = kyubi_base::secrets::store(&config).unwrap();
        store.put(AUTHORITY_KEY, "an earlier build's key").unwrap();
        let first = name_site(&config, "kyubi.plant.example").unwrap();
        assert_eq!(
            permitted(&first.authority),
            (vec!["kyubi.plant.example".to_owned()], true)
        );
        assert!(!store.holds(AUTHORITY_KEY), "no authority key is kept");
        assert!(store.holds(DOOR_KEY));
        let words = said(&first);
        assert!(words.contains("Site authority (new)"), "{words}");
        assert!(words.contains("its key was not kept"), "{words}");
        assert!(words.contains("Remove an earlier"), "{words}");
        // Again: a new authority (another key, another fingerprint), still constrained.
        let again = name_site(&config, "kyubi.plant.example").unwrap();
        assert_ne!(again.fingerprint, first.fingerprint);
        assert!(!store.holds(AUTHORITY_KEY));
        assert_eq!(permitted(&again.authority).0, ["kyubi.plant.example"]);
    }

    #[test]
    fn a_site_is_a_host_name_never_an_address() {
        let named = site("Kyubi.Plant.Example", 9443).unwrap();
        assert_eq!(named.hostname, "kyubi.plant.example");
        assert_eq!(named.origin, "https://kyubi.plant.example:9443");
        assert_eq!(
            site("kyubi.local", 443).unwrap().origin,
            "https://kyubi.local"
        );
        for refused in [
            "192.168.1.20",
            "[::1]",
            "::1",
            "",
            "bad_name",
            "a..b",
            "-x.local",
        ] {
            assert!(site(refused, 9443).is_err(), "{refused}");
        }
        assert!(
            site("192.168.1.20", 9443)
                .unwrap_err()
                .contains("IP address")
        );
    }
}
