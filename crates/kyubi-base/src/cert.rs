//! Portable identity CLI over the installed package's declared Setup actions.
use crate::cli::CertCreateArgs;
use anyhow::{Context as _, Result, ensure};
use kyubi_adapter_contract::{
    adapter_capabilities::{SetupContext, SetupFactory},
    connection_setup::SetupIntent,
};
use std::{path::Path, sync::Arc};

/// Review or confirm a declared local identity action. No protocol/PKI layout
/// is interpreted here; each request owns an independent package session.
pub fn create(
    config: &Path,
    args: &CertCreateArgs,
    build: impl FnOnce(
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> Result<Arc<dyn SetupFactory>>,
) -> Result<()> {
    let stored_policy = kyubi_collector::settings::effective(config)?;
    let days = lifetime(stored_policy, args.days)?;
    let mut policy = stored_policy;
    policy.security.validity_days =
        std::num::NonZeroU32::new(days).context("Invalid identity lifetime")?;
    let channels = kyubi_collector::workspace::load_for_edit(config)?;
    let edge = channels.edge_id(args.edge.as_deref())?;
    let definition = channels
        .installed
        .definitions(policy.security)
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|definition| definition.connection.id == args.device)
        .context("Unknown installed source; use connections list")?;
    definition
        .connection
        .validate(policy.admission)
        .map_err(anyhow::Error::msg)?;
    let head = kyubi_collector::workspace::collection_head(
        config,
        &kyubi_collector::state::store(config),
    )?;
    let actor = kyubi_collector::mapping_history::who(None)?.to_string();
    let context = SetupContext {
        connection: args.device.clone(),
        actor,
        configuration: kyubi_collector::mapping_commit::digest_of(&serde_json::to_vec(&(
            &head,
            edge.as_str(),
            &definition,
            policy,
        ))?),
        now_ms: kyubi_collector::log_view::now().get(),
    };
    let factory = build(edge, policy)?;
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let mut setup = factory.setup(&definition.instance()).await?;
        let result = async {
            let intent = if args.replace {SetupIntent::ReplaceIdentity} else {SetupIntent::CreateIdentity};
            let actions: Vec<_> = setup.declaration().actions.iter().filter(|action| action.intent == Some(intent)).collect();
            ensure!(actions.len() == 1, "Installed adapter must declare exactly one requested identity action; use its declared preparation actions otherwise");
            let action = actions[0].id.clone();
            let proposal = setup.review(definition.connection.settings.clone(), action.clone(), context.clone()).await
                .context("Identity action refused; inspect existing material and the adapter's preparation requirements before retrying")?;
            let binding = kyubi_collector::mapping_commit::digest_of(&serde_json::to_vec(&(&context.configuration, &context.actor, &action, &proposal.digest))?);
            println!("{}", proposal.report.summary);
            report(proposal.report);
            println!("Review digest: {binding}");
            if let Some(expected) = &args.confirm {
                ensure!(expected == &binding, "Identity, source, policy or requested lifetime changed; review again");
                let store = kyubi_collector::state::store(config);
                let _lock = kyubi_collector::files::lock_destination(&store)?;
                ensure!(kyubi_collector::workspace::collection_head(config, &store)? == head && kyubi_collector::settings::effective(config)? == stored_policy,
                    "Workspace or policy changed during review; review again");
                let completed = setup.confirm(definition.connection.settings.clone(), action, context, proposal.digest).await
                    .context("Local identity action may have completed; inspect the package receipts and identity material before retrying")?;
                println!("{}", completed.summary);
                report(completed);
                println!("Local identity preparation settled. Source trust, connection testing, runtime activation and command approval remain separate.");
            } else {
                println!("Review only. Repeat this command with --confirm {binding} to approve the exact local action. No identity or trust was changed.");
            }
            Ok::<_,anyhow::Error>(())
        }.await;
        let closed = setup.close().await;
        result?; closed?;
        Ok(())
    })
}
fn report(report: kyubi_adapter_contract::connection_setup::SetupReport) {
    let mut table = crate::style::table(&["Detail", "Identity action"]);
    for (label, value) in report.details {
        table.add_row([label, value]);
    }
    println!("{table}");
}

fn lifetime(
    mut policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    requested: Option<u32>,
) -> anyhow::Result<u32> {
    policy.validate()?;
    if let Some(days) = requested {
        policy.security.validity_days = std::num::NonZeroU32::new(days)
            .ok_or_else(|| anyhow::anyhow!("Certificate lifetime must be positive days"))?;
        anyhow::ensure!(
            days <= policy.admission.max_lifetime_days.get(),
            "Certificate lifetime exceeds configured admission.max_lifetime_days ({})",
            policy.admission.max_lifetime_days
        );
        policy.validate()?;
    }
    Ok(policy.security.validity_days.get())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn desired_lifetime_and_explicit_override_share_admission() {
        let mut policy = kyubi_collector::settings::bootstrap();
        assert_eq!(
            lifetime(policy, None).unwrap(),
            policy.security.validity_days.get()
        );
        policy.security.validity_days = std::num::NonZeroU32::new(14).unwrap();
        assert_eq!(lifetime(policy, None).unwrap(), 14);
        assert_eq!(lifetime(policy, Some(21)).unwrap(), 21);
        assert!(lifetime(policy, Some(0)).is_err());
        assert!(lifetime(policy, Some(policy.admission.max_lifetime_days.get() + 1)).is_err());
        policy.security.validity_days =
            std::num::NonZeroU32::new(policy.admission.max_lifetime_days.get() + 1).unwrap();
        assert!(
            lifetime(policy, Some(21)).is_err(),
            "an explicit value does not mask an invalid stored policy"
        );
    }
}
