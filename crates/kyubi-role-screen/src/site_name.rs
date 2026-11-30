//! The site's name (`kyubi first-run site-name <host name>`): security keys sign only for a
//! host name over https, never for an IP address, so the front door needs a name and a
//! certificate for it. Made on this computer, offline: the site's own certificate authority
//! (once; its key stays in the local secret store), the front door's certificate for the name
//! issued by it, the front door settings turned to https, and the name the screens and the first
//! approval policy sign for (`site-name.toml`). Each computer that opens Kyubi trusts the
//! authority's certificate once; nothing here reaches the internet.
use crate::front_door::approvals::SITE_FILE;
use anyhow::{Context as _, anyhow};
use kyubi_security::approval::webauthn::Site;
use kyubi_security::issue::{FlagSet, Identity, KeyUsages, Request};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The store's name for the site authority's private key.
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
    /// Whether the authority was made now (else the one already here was used).
    pub(crate) new_authority: bool,
}

/// Name the site `hostname`: authority (once), the front door's certificate, https settings,
/// and `site-name.toml`.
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
    // The authority: the one already here, else a new one.
    let existing = std::fs::read(&authority_file).ok().and_then(|pem| {
        let key = kyubi_base::secrets::resolver(config)
            .resolve(
                &format!("{}:{AUTHORITY_KEY}", kyubi_engine_api::SECRET_SCHEME),
                kyubi_collector::settings::bootstrap()
                    .runtime
                    .runtime_input_max_bytes,
            )
            .ok()?;
        Identity::from_pem(&pem, key.expose()).ok()
    });
    let new_authority = existing.is_none();
    let authority = match existing {
        Some(authority) => authority,
        None => {
            let subject = format!("CN=Kyubi site authority {}", site.hostname);
            let made = Identity::issue(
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
                None,
            )
            .map_err(|e| anyhow!("cannot make the site authority: {e}"))?;
            store
                .put(AUTHORITY_KEY, &made.private_key_pem()?)
                .map_err(|e| anyhow!("cannot keep the authority's key: {e}"))?;
            kyubi_fs::save(&authority_file, made.certificate_pem()?.as_bytes())?;
            made
        }
    };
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
        new_authority,
    })
}

/// What the person reads after naming the site.
pub(crate) fn said(made: &Made) -> String {
    let nl = if cfg!(windows) { "\r\n" } else { "\n" };
    let a = made.authority.display();
    [
        format!("Site name: {}", made.site.hostname),
        format!("Open Kyubi at: {}/", made.site.origin),
        format!(
            "Site authority ({}): {a}",
            if made.new_authority { "new" } else { "kept" }
        ),
        format!("Its fingerprint (SHA-256): {}", made.fingerprint),
        String::new(),
        "Restart Kyubi, then on each computer that opens it:".into(),
        format!(
            "  1. Make {} reach this computer (the site's DNS, or a line in the hosts file).",
            made.site.hostname
        ),
        "  2. Trust the site authority once, comparing the fingerprint:".into(),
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
