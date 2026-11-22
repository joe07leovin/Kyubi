//! `kyubi kokonoe`: a person's choices about a destination's bookmark and set-aside records.
use anyhow::Context as _;

/// `kyubi kokonoe bookmark <destination> <beginning|now|SEQ>`: a person's choice after a
/// bookmark could not be trusted. Writes the bookmark, then lets the destination continue.
pub fn bookmark(
    config: &std::path::Path,
    destination: &str,
    from: &str,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    use kyubi_adapter_contract::adapter_sink::SetAsideStore as _;
    let channels = kyubi_collector::workspace::load(config)?;
    let destinations = channels
        .kokonoe
        .clone()
        .context("No enabled installed destinations configured")?;
    anyhow::ensure!(
        destinations.iter().any(|d| d.id == destination),
        "No enabled destination named {destination}"
    );
    let log = kyubi_core::LogId::raw(channels.edge_id(None)?);
    let head = || -> anyhow::Result<Option<kyubi_core::SeqId>> {
        use kyubi_core::LogReplay as _;
        let reader = kyubi_collector::log_view::open(&channels.log_dir(), owners)?;
        Ok(reader
            .checked_head()
            .map_err(|e| anyhow::anyhow!("the log head could not be read: {e}"))?
            .map(|h| h.id()))
    };
    let at = match from {
        "beginning" => None,
        "now" => head()?,
        number => {
            let at =
                kyubi_core::SeqId::new(number.parse().with_context(|| {
                    format!("{number} is not beginning, now or a record number")
                })?)?;
            anyhow::ensure!(
                Some(at) <= head()?,
                "record {at} is after the last sealed record"
            );
            Some(at)
        }
    };
    let root = std::path::absolute(
        kyubi_collector::state::dir(config).join(kyubi_collector::run_kokonoe::DIR),
    )?;
    let store = kyubi_collector::run_kokonoe::positions(&root);
    store
        .set(destination, &log, at)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    store
        .resume(destination, &log)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!(
        "{destination}: continues after record {} ({from})",
        at.map_or(0, kyubi_core::SeqId::get)
    );
    Ok(())
}
/// `kyubi kokonoe resend <destination>`: resend set-aside records after the cause is fixed.
pub fn resend(
    config: &std::path::Path,
    destination: &str,
    credentials: std::sync::Arc<dyn kyubi_credentials::CredentialProvider>,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let channels = kyubi_collector::workspace::load(config)?;
    let edge = channels.edge_id(None)?;
    let destinations = channels
        .kokonoe
        .clone()
        .context("No enabled installed destinations configured")?;
    let prepared = kyubi_collector::run_kokonoe::Pinned::capture(
        &destinations,
        &channels,
        &kyubi_collector::workspace::sources(&channels),
        &edge,
        config,
        owners,
    )?
    .with_credentials(credentials)?
    .build()?;
    let log = kyubi_core::LogId::raw(edge);
    let report = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(prepared.resend(destination, &log))?;
    println!(
        "{destination}: {} resent and confirmed | {} still refused{}",
        report.delivered,
        report.refused,
        report
            .cause
            .as_ref()
            .map_or(String::new(), |cause| format!(" ({cause})"))
    );
    println!(
        "{destination}: {}",
        if report.resumed {
            "delivery continues"
        } else {
            "still stopped; fix the cause and resend again"
        }
    );
    Ok(())
}
