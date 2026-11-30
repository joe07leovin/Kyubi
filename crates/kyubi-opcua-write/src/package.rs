//! The installed write-driver package: its manifest, and the `open` that reads
//! the reviewed write operating policy from the settings document (the same
//! owner the workspace reviews) and builds one [`OpcUaWriteDriver`].
use crate::OpcUaWriteDriver;
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{Declaration, DriverOpen, WRITE_CONTRACT};
use kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner as _;
use kyubi_core::SourceChannel;
use kyubi_opcua_common::write_settings::{WriteSettings, WriteSettingsOwner};
use std::num::{NonZeroU64, NonZeroUsize};

const POLICY: &str = include_str!("../../../connectors/kyubi-opcua-write/policy.toml");

/// Package-owned bounds.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Adapter id of the channels written (the reader's namespace).
    pub adapter: String,
    /// Protocols named in the manifest.
    pub protocols: Vec<String>,
    /// Worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Pipe frame bound.
    pub frame_bytes: NonZeroUsize,
    /// Open wait.
    pub open_ms: NonZeroU64,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid or the inventory is not.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let mut manifest = AdapterManifest::native(
        WriteSettingsOwner
            .declaration()
            .map_err(|error| error.to_string())?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        WRITE_CONTRACT,
        ResourceKind::Write,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = policy.protocols;
    manifest.command = Some(Declaration {
        adapter: Some(policy.adapter),
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
    });
    Ok(manifest)
}

/// The effective settings: the retained draft over the document, the
/// document's own table, or the frozen historical policy with no document.
///
/// # Errors
/// The document or draft is invalid.
pub fn settings(open: &DriverOpen) -> Result<WriteSettings, String> {
    let owner = WriteSettingsOwner;
    let Some(text) = open.document.as_deref() else {
        return Ok(WriteSettings::legacy_019());
    };
    let document = match &open.saved {
        Some(draft) => owner
            .restore_saved(text, draft)
            .map_err(|error| error.to_string())?,
        None => text.to_owned(),
    };
    let requested = owner.read(&document).map_err(|error| error.to_string())?;
    WriteSettings::from_draft(&requested)
}

/// The settings document's table naming a point's fence.
pub const FENCE_TABLE: &str = "opcua_write_fence";

/// The point's fence from the document's `[opcua_write_fence]` (`form` `method-call` or
/// `none`, `keeps` `retentive`, `object` and `method` node addresses); none without the table.
///
/// # Errors
/// An unknown key or form, a forgetful server (this package names no restart signal), or an
/// address that is not a node address.
pub fn fence(document: Option<&str>) -> Result<Option<crate::MethodFence>, String> {
    let document: toml::Table = toml::from_str(document.unwrap_or_default())
        .map_err(|_| "settings document is not TOML")?;
    let Some(table) = document.get(FENCE_TABLE).and_then(toml::Value::as_table) else {
        return Ok(None);
    };
    if let Some(unknown) = table
        .keys()
        .find(|k| !["form", "keeps", "object", "method"].contains(&k.as_str()))
    {
        return Err(format!("unknown fence setting {unknown}"));
    }
    let text = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
    };
    let declared = kyubi_write_process::fence::declare(
        text("form"),
        &[crate::FORM],
        if text("keeps").is_empty() {
            "retentive"
        } else {
            text("keeps")
        },
        false,
    )?;
    if !matches!(
        declared,
        kyubi_command_contract::write::Fencing::Fenced { .. }
    ) {
        return Ok(None);
    }
    let node = |key: &str| {
        text(key)
            .parse::<kyubi_opcua_common::NodeAddress>()
            .map_err(|_| format!("fence {key} is not a node address"))
    };
    Ok(Some(crate::MethodFence {
        object: node("object")?,
        method: node("method")?,
    }))
}

/// Build the driver for `channel` from the open frame; returns it and the
/// canonical settings (JSON text) the gateway binds into its policy digest.
///
/// With the person's simulator consent (`acknowledge_insecure`) the driver keeps the loopback
/// simulator profile; without it only the production profile opens: the settings document's
/// `[opcua_write_security]` (signed and encrypted, the certificate store, a login that is not
/// anonymous), its user name and password resolved from the open frame's secrets by reference.
///
/// # Errors
/// Invalid settings, or a target or endpoint the chosen profile refuses.
pub fn open(
    channel: SourceChannel,
    open: &DriverOpen,
) -> Result<(OpcUaWriteDriver, String), String> {
    let settings = settings(open)?;
    let fence = fence(open.document.as_deref())?;
    let fenced = |driver: OpcUaWriteDriver| match &fence {
        Some(fence) => driver.with_fence(fence.clone()),
        None => driver,
    };
    if !open.acknowledge_insecure {
        let security = kyubi_opcua_common::secure::WriteSecurity::from_document(
            open.document.as_deref().unwrap_or_default(),
        )?;
        let login = match &security.identity {
            kyubi_opcua_common::secure::Identity::UserName { user, password } => {
                let secret = |reference: &String| {
                    open.secrets
                        .0
                        .get(reference)
                        .cloned()
                        .ok_or_else(|| format!("credential {reference} was not delivered"))
                };
                Some((secret(user)?, secret(password)?))
            }
            _ => None,
        };
        let canonical = serde_json::json!({
            "operating": settings,
            "security": security.canonical(),
        })
        .to_string();
        let driver =
            OpcUaWriteDriver::production(open.endpoint.clone(), channel, settings, security, login)
                .map_err(|error| error.to_string())?;
        return Ok((fenced(driver), canonical));
    }
    let driver = OpcUaWriteDriver::demo_with_settings(
        open.endpoint.clone(),
        channel,
        open.state.clone().into(),
        open.acknowledge_insecure,
        settings,
    )
    .map_err(|error| error.to_string())?;
    let canonical = serde_json::to_string(&settings).map_err(|error| error.to_string())?;
    Ok((fenced(driver), canonical))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn frame(acknowledge: bool, document: Option<&str>) -> DriverOpen {
        DriverOpen {
            device: "plc".into(),
            address: "nsu=urn:plant;s=SP".into(),
            endpoint: "opc.tcp://10.0.0.1:4840".into(),
            state: std::env::temp_dir().display().to_string(),
            acknowledge_insecure: acknowledge,
            document: document.map(str::to_owned),
            saved: None,
            encoding: Some("i16be".into()),
            secrets: Default::default(),
        }
    }
    fn channel() -> SourceChannel {
        let mut target = kyubi_command_contract::testing::target();
        target.adapter = "opcua".into();
        target
    }

    #[test]
    fn without_simulator_consent_only_a_secured_signed_in_session_opens() {
        // No consent, no security table: refused, never opened anonymously.
        let error = open(channel(), &frame(false, None)).err().unwrap();
        assert!(error.contains("secured session"), "{error}");
        // Consent keeps the loopback simulator profile: a plant address is refused.
        assert!(open(channel(), &frame(true, None)).is_err());
        let document = format!(
            "[opcua_write_security]\nmode = 'sign_and_encrypt'\npki_dir = '{}'\nusername = 'env:W_USER'\npassword = 'env:W_PASSWORD'\n",
            std::env::temp_dir()
                .display()
                .to_string()
                .replace('\\', "/")
        );
        // Signing alone is refused at open, with its reason.
        let error = open(
            channel(),
            &frame(false, Some(&document.replace("sign_and_encrypt", "sign"))),
        )
        .err()
        .unwrap();
        assert!(error.contains("signed and encrypted"), "{error}");
        // The login's values are not in the frame: refused.
        let error = open(channel(), &frame(false, Some(&document)))
            .err()
            .unwrap();
        assert!(error.contains("not delivered"), "{error}");
        let mut secured = frame(false, Some(&document));
        secured
            .secrets
            .0
            .insert("env:W_USER".into(), "writer".into());
        secured
            .secrets
            .0
            .insert("env:W_PASSWORD".into(), "secret".into());
        let (_, canonical) = open(channel(), &secured).unwrap();
        // The policy the gateway binds names the profile, never the secret.
        assert!(
            canonical.contains("\"mode\":\"sign_and_encrypt\"") && !canonical.contains("secret")
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod fence_tests {
    use super::*;
    use kyubi_command_contract::write::{FencePair, WriteDriver as _};

    #[test]
    fn a_method_call_fence_is_named_in_its_table_or_the_point_is_unfenced() {
        assert_eq!(fence(None).unwrap(), None);
        assert_eq!(
            fence(Some("[opcua_write_fence]\nform = 'none'\n")).unwrap(),
            None
        );
        let named = "[opcua_write_fence]\nform = 'method-call'\nobject = 'nsu=urn:plant;s=Fence'\nmethod = 'nsu=urn:plant;s=Fence.Write'\n";
        let found = fence(Some(named)).unwrap().unwrap();
        assert_eq!(found.method.to_string(), "nsu=urn:plant;s=Fence.Write");
        for refused in [
            "[opcua_write_fence]\nform = 'method-call'\nkeeps = 'reseed'\nobject = 'nsu=urn:plant;s=F'\nmethod = 'nsu=urn:plant;s=F.W'\n",
            "[opcua_write_fence]\nform = 'register-block'\n",
            "[opcua_write_fence]\nform = 'method-call'\nobject = 'not a node'\nmethod = 'nsu=urn:plant;s=F.W'\n",
            "[opcua_write_fence]\nform = 'method-call'\nextra = 1\n",
        ] {
            assert!(fence(Some(refused)).is_err(), "{refused}");
        }
        // The one Call carries the pair, the request and the value, in that order.
        let call = crate::fence_call(
            opcua::types::NodeId::new(2, "Fence"),
            opcua::types::NodeId::new(2, "Fence.Write"),
            FencePair {
                generation: 3,
                sequence: 9,
            },
            77,
            opcua::types::Variant::Int16(-5),
        );
        assert_eq!(
            call.input_arguments.unwrap(),
            vec![
                opcua::types::Variant::UInt64(3),
                opcua::types::Variant::UInt64(9),
                opcua::types::Variant::UInt64(77),
                opcua::types::Variant::Int16(-5),
            ]
        );
        let mut frame = DriverOpen {
            device: "plc".into(),
            address: "nsu=urn:plant;s=SP".into(),
            endpoint: "opc.tcp://127.0.0.1:4840".into(),
            state: std::env::temp_dir().display().to_string(),
            acknowledge_insecure: true,
            document: None,
            saved: None,
            encoding: Some("i16be".into()),
            secrets: Default::default(),
        };
        let mut channel = kyubi_command_contract::testing::target();
        channel.adapter = "opcua".into();
        channel.address = kyubi_core::ChannelAddress::new("nsu=urn:plant;s=SP").unwrap();
        let (driver, _) = open(channel.clone(), &frame).unwrap();
        kyubi_write_process::contract::unfenced(&driver);
        frame.document = Some(named.into());
        let (driver, _) = open(channel, &frame).unwrap();
        assert!(matches!(
            driver.fencing(),
            kyubi_command_contract::write::Fencing::Fenced { .. }
        ));
    }
}
