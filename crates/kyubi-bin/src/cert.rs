//! `kyubi cert create --device <id>`: create the client certificate
//! of a secured OPC UA device, ready to give to the PLC's owner (ADR 0008,
//! "Security").
//!
//! What to do with it goes to standard output; the certificate itself is a
//! file in the device's `pki_dir`.

use std::path::Path;

use kyubi_connectors::opcua::{application_uri, create_client_certificate};

use crate::browse::find;
use crate::cli::CertCreateArgs;

/// Runs `cert create`.
pub fn create(config: &Path, args: &CertCreateArgs) -> anyhow::Result<()> {
    let channels = crate::workspace::load_for_edit(config)?;
    let device = find(&channels.opcua, &args.device)?;
    let edge = channels.edge_id(args.edge.as_deref())?;
    let _identity_lock = if let Some(pki) = device.security.pki_dir() {
        crate::mapping_bundle::create_dir_durable(pki)?;
        Some(crate::mapping_export::lock_destination(&pki.join("setup"))?)
    } else {
        None
    };
    let cert = create_client_certificate(device, &edge, args.days, args.replace)?;
    println!(
        "Created the client certificate of OPC UA device {:?}.

  Certificate: {}
  Thumbprint:  {}
  Application: {}
  Valid until: {}
  Private key: {} (owner only; never leaves this machine)

Give the certificate file to the owner of {} and ask them to trust it for a
user with read rights only. Server certificates this device sees are put in
{}/rejected/ until you move them to {}/trusted/.",
        device.id.as_str(),
        cert.cert.display(),
        cert.thumbprint,
        application_uri(device, &edge),
        cert.not_after_text,
        cert.key.display(),
        device.endpoint.as_str(),
        pki(device),
        pki(device),
    );
    Ok(())
}

fn pki(device: &kyubi_connectors::opcua::OpcUaDevice) -> String {
    device
        .security
        .pki_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}
