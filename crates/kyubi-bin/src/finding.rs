//! Finding devices: composition and plain-words commands. The shared host enforces the
//! asking rules; this file only wires files, readers and the signed setting together.
//! A proposal never becomes a source here: a person uses the normal connections path.
use anyhow::{Context as _, Result, anyhow, bail};
use kyubi_config::finding::{self as setting, Range, Signature};
use kyubi_core::{
    adapter::ResourceKind,
    adapter_capabilities::SourceDefinition,
    finding::{Book, Confirmed, Found, HowFound, Merge},
};
use kyubi_source_process::finding::{self as host, Event};
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

struct Paths {
    setting: PathBuf,
    policy: PathBuf,
    proposals: PathBuf,
    questions: PathBuf,
}
fn paths(config: &Path) -> Paths {
    let dir = crate::state::dir(config).join("finding");
    Paths {
        setting: dir.join("setting.toml"),
        policy: dir.join("policy.toml"),
        proposals: dir.join("proposals.json"),
        questions: dir.join("questions.jsonl"),
    }
}
fn now_ms() -> i64 {
    crate::log_view::now().get()
}
fn signed(by: Option<&str>) -> Result<Signature> {
    Ok(Signature {
        by: crate::mapping_history::who(by)?.to_string(),
        at_ms: now_ms(),
    })
}
fn read_book(path: &Path, rules: &setting::Policy) -> Result<Book> {
    match kyubi_fs::read_bounded(path, rules.document_bytes) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is damaged", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}
/// Merge observations into the stored proposals under their lock.
fn record(
    config: &Path,
    rules: &setting::Policy,
    edit: impl FnOnce(&mut Book) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let p = paths(config);
    kyubi_fs::create_dir_durable(p.proposals.parent().context("no state folder")?)?;
    let _lock = crate::mapping_export::lock_destination(&p.proposals)?;
    let mut book = read_book(&p.proposals, rules)?;
    let lines = edit(&mut book)?;
    book.resemble(&confirmed(config)?);
    let bytes = serde_json::to_vec_pretty(&book)?;
    anyhow::ensure!(
        bytes.len() <= rules.document_bytes.get(),
        "Proposals would exceed the finding policy's document_bytes; nothing changed"
    );
    crate::mapping_export::write_atomically(&p.proposals, &bytes)?;
    Ok(lines)
}
fn merge(book: &mut Book, found: Found, rules: &setting::Policy) -> Result<String> {
    let address = found.address;
    let how = found.how;
    Ok(
        match book
            .record(found, rules.proposals.get())
            .map_err(anyhow::Error::msg)?
        {
            Merge::New => format!("{address}: new proposal ({})", how.word()),
            Merge::Again => format!("{address}: seen again ({}); still one proposal", how.word()),
        },
    )
}
fn signals(config: &Path) -> Result<Vec<SourceDefinition>> {
    let policy = crate::settings::effective(config)?;
    crate::workspace::load_for_edit(config)?
        .installed
        .definitions_for(ResourceKind::Signals, policy.security)
        .map_err(anyhow::Error::msg)
}
fn confirmed(config: &Path) -> Result<Vec<Confirmed>> {
    Ok(signals(config)?
        .into_iter()
        .map(|d| Confirmed {
            device: d.connection.id,
            reader: d.connection.adapter,
            values: d.connection.settings.values.into_values().collect(),
        })
        .collect())
}
fn reader(config: &Path, id: &str) -> Result<SourceDefinition> {
    signals(config)?
        .into_iter()
        .find(|d| d.connection.id == id)
        .context("Unknown reader connection; install its package and set up a connection first")
}

pub(crate) fn command(
    config: &Path,
    args: &crate::cli::FindingCommand,
    build: impl FnOnce(
        kyubi_core::EdgeId,
        kyubi_core::configuration::ConfigurationPolicy,
    ) -> Result<Arc<kyubi_source_process::Factory>>,
) -> Result<()> {
    use crate::cli::{FindingCommand as C, NeverAskCommand as N};
    let p = paths(config);
    let rules = setting::policy(&p.policy).map_err(anyhow::Error::msg)?;
    let change = |edit: &mut dyn FnMut(&mut setting::Setting) -> Result<(), String>| {
        setting::change(&p.setting, &rules, |s| edit(s)).map_err(anyhow::Error::msg)
    };
    match args {
        C::Show => show(&p, &rules)?,
        C::On { way, by } => {
            let who = signed(by.as_deref())?;
            change(&mut |s| s.turn(way, Some(who.clone())))?;
            println!(
                "{} is on (by {}). Nothing is sent on the network.",
                if way == "listen" { "Listening" } else { "Finding from files" },
                who.by
            );
        }
        C::Off { way, by } => {
            signed(by.as_deref())?;
            change(&mut |s| s.turn(way, None))?;
            println!(
                "{} is off.",
                if way == "listen" { "Listening" } else { "Finding from files" }
            );
        }
        C::FromNames => {
            let current = setting::load(&p.setting, &rules).map_err(anyhow::Error::msg)?;
            if current.files.is_none() {
                bail!("Finding from files is off; turn it on with `finding on files`");
            }
            let rows = crate::names::file_rows(config)?;
            let at_ms = now_ms();
            let mut skipped = 0;
            let lines = record(config, &rules, |book| {
                let mut lines = Vec::new();
                for row in rows {
                    let Ok(address) = row.address.trim().parse::<IpAddr>() else {
                        skipped += 1;
                        continue;
                    };
                    let what = if row.label.is_empty() {
                        format!("listed in {}", row.source)
                    } else {
                        format!("{} (listed in {})", row.label, row.source)
                    };
                    lines.push(merge(
                        book,
                        Found {
                            address,
                            how: HowFound::File,
                            what,
                            reader: None,
                            evidence: format!(
                                "file {} for {} sha256 {}",
                                row.source, row.device, row.digest
                            ),
                            at_ms,
                        },
                        &rules,
                    )?);
                }
                Ok(lines)
            })?;
            for line in &lines {
                println!("{line}");
            }
            println!(
                "{} address(es) taken from files; {skipped} row(s) were not network addresses. Nothing was sent.",
                lines.len()
            );
        }
        C::Listen { reader: id, seconds } => {
            let current = setting::load(&p.setting, &rules).map_err(anyhow::Error::msg)?;
            if current.listen.is_none() {
                bail!("Listening is off; turn it on with `finding on listen`");
            }
            let window_ms = seconds.saturating_mul(1000);
            anyhow::ensure!(
                window_ms > 0 && window_ms <= rules.listen_ms.get(),
                "Listen for 1 to {} seconds (finding policy)",
                rules.listen_ms.get() / 1000
            );
            let definition = reader(config, id)?;
            let policy = crate::settings::effective(config)?;
            let edge = crate::workspace::load_for_edit(config)?.edge_id(None)?;
            let factory = build(edge, policy)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let heard = runtime.block_on(async {
                let mut finder = factory
                    .finder(&definition)
                    .await
                    .map_err(|e| anyhow!("{e}"))?;
                host::listen(&mut finder, window_ms, rules.heard.get())
                    .await
                    .map_err(anyhow::Error::msg)
            })?;
            let at_ms = now_ms();
            let lines = record(config, &rules, |book| {
                heard
                    .into_iter()
                    .map(|answer| {
                        merge(
                            book,
                            Found {
                                address: answer.address,
                                how: HowFound::Heard,
                                what: answer.what,
                                reader: Some((definition.connection.adapter.clone(), answer.fits)),
                                evidence: format!("heard through {id} for {seconds} s"),
                                at_ms,
                            },
                            &rules,
                        )
                    })
                    .collect()
            })?;
            for line in &lines {
                println!("{line}");
            }
            println!(
                "Listened {seconds} s through {id}; heard {} device(s). Nothing was sent.",
                lines.len()
            );
        }
        C::Approve {
            range,
            every_ms,
            wait_ms,
            confirm,
            by,
        } => {
            let range = Range::parse(range).map_err(anyhow::Error::msg)?;
            match confirm {
                None => {
                    let current = setting::load(&p.setting, &rules).map_err(anyhow::Error::msg)?;
                    let digest = current
                        .review(&rules, range, *every_ms, *wait_ms)
                        .map_err(anyhow::Error::msg)?;
                    println!(
                        "Asking would send one read-only question to each of {} address(es) in {range},",
                        range.count()
                    );
                    println!(
                        "at most one every {every_ms} ms, waiting at most {wait_ms} ms for each answer."
                    );
                    println!("Never-ask entries are skipped. Nothing is approved yet.");
                    println!("Review digest: {digest}");
                    println!("Sign it with --confirm {digest}");
                }
                Some(digest) => {
                    let who = signed(by.as_deref())?;
                    change(&mut |s| {
                        s.approve(&rules, (range, *every_ms, *wait_ms), digest, who.clone())
                    })?;
                    println!(
                        "Approved {range}, one question every {every_ms} ms at most, signed by {}.",
                        who.by
                    );
                }
            }
        }
        C::Ask { reader: id } => ask(config, &p, &rules, id, build)?,
        C::Stop { by } => {
            let who = signed(by.as_deref())?;
            let mut was = false;
            change(&mut |s| s.stop(who.clone()).map(|w| was = w))?;
            println!(
                "{} Asking ends before the next question; approve a range again to restart.",
                if was {
                    format!("Stopped by {}; the approval is withdrawn.", who.by)
                } else {
                    format!("Stopped by {}; there was no approval.", who.by)
                }
            );
        }
        C::NeverAsk(N::Add { range, note, by }) => {
            let range = Range::parse(range).map_err(anyhow::Error::msg)?;
            let who = signed(by.as_deref())?;
            change(&mut |s| s.never_add(&rules, range, note.clone(), who.clone()))?;
            println!("{range} will never be asked (added by {}).", who.by);
        }
        C::NeverAsk(N::Remove { range, by }) => {
            let range = Range::parse(range).map_err(anyhow::Error::msg)?;
            let who = signed(by.as_deref())?;
            let mut withdrawn = false;
            change(&mut |s| s.never_remove(range, who.clone()).map(|w| withdrawn = w))?;
            println!("{range} removed from the never-ask list.");
            if withdrawn {
                println!("The approval was withdrawn; review and sign a range again to ask.");
            }
        }
    }
    Ok(())
}

fn ask(
    config: &Path,
    p: &Paths,
    rules: &setting::Policy,
    id: &str,
    build: impl FnOnce(
        kyubi_core::EdgeId,
        kyubi_core::configuration::ConfigurationPolicy,
    ) -> Result<Arc<kyubi_source_process::Factory>>,
) -> Result<()> {
    // Refuse before launching anything when there is no signed approval.
    let first = setting::load(&p.setting, rules)
        .and_then(|s| s.gate(rules))
        .map_err(anyhow::Error::msg)?;
    let definition = reader(config, id)?;
    let policy = crate::settings::effective(config)?;
    let edge = crate::workspace::load_for_edit(config)?.edge_id(None)?;
    let factory = build(edge, policy)?;
    let mut journal = host::Journal::open(&p.questions, rules.document_bytes)
        .map_err(anyhow::Error::msg)?;
    println!(
        "Asking {} through {id}: one question every {} ms at most. Stop with `kyubi finding stop`.",
        first.range, first.every_ms
    );
    let adapter = definition.connection.adapter.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut failure = None;
    let summary = runtime.block_on(async {
        let mut finder = factory
            .finder(&definition)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        host::ask(
            id,
            &mut || setting::load(&p.setting, rules).and_then(|s| s.gate(rules)),
            &mut finder,
            &mut journal,
            &now_ms,
            &mut |event| {
                if failure.is_some() {
                    return;
                }
                let at_ms = now_ms();
                let result = record(config, rules, |book| {
                    Ok(vec![match event {
                        Event::Asked {
                            address,
                            answer: Some(answer),
                        } => {
                            merge(
                                book,
                                Found {
                                    address: *address,
                                    how: HowFound::Asked,
                                    what: answer.what.clone(),
                                    reader: Some((adapter.clone(), answer.fits.clone())),
                                    evidence: format!("asked through {id}"),
                                    at_ms,
                                },
                                rules,
                            )?;
                            format!("{address}: answered: {}", answer.what)
                        }
                        Event::Asked {
                            address,
                            answer: None,
                        } => {
                            if book.silent(*address, at_ms) {
                                format!("{address}: no answer; it answered before, so it is flagged (kept)")
                            } else {
                                format!("{address}: no answer")
                            }
                        }
                        Event::Failed { address, reason } => {
                            format!("{address}: the reader failed ({reason:?}); not asked again")
                        }
                        Event::Skipped { address, entry } => {
                            format!("{address}: skipped, on the never-ask list ({entry})")
                        }
                    }])
                });
                match result {
                    Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
                    Err(e) => failure = Some(e),
                }
            },
        )
        .await
        .map_err(anyhow::Error::msg)
    })?;
    if let Some(e) = failure {
        return Err(e.context("Proposals could not be saved; the question records are kept"));
    }
    println!(
        "{} question(s) sent, each sealed in the question record before it left.",
        summary.questions
    );
    if let Some(why) = summary.stopped {
        println!("Asking ended early: {why}");
    }
    Ok(())
}

fn show(p: &Paths, rules: &setting::Policy) -> Result<()> {
    let current = setting::load(&p.setting, rules).map_err(anyhow::Error::msg)?;
    let on = |s: &Option<Signature>| {
        s.as_ref()
            .map_or("off".to_owned(), |s| format!("on (by {})", s.by))
    };
    println!("From files: {}", on(&current.files));
    println!("Listening: {}", on(&current.listen));
    match current.gate(rules) {
        Ok(gate) => println!(
            "Asking: approved {} every {} ms, wait {} ms, signed by {}",
            gate.range,
            gate.every_ms,
            gate.wait_ms,
            current
                .approval
                .as_ref()
                .map_or("", |a| a.signed.by.as_str())
        ),
        Err(why) => println!("Asking: not allowed ({why})"),
    }
    if let Some(stop) = &current.stopped {
        println!("Last stop: by {}", stop.by);
    }
    if current.never_ask.is_empty() {
        println!("Never ask: (empty)");
    }
    for entry in &current.never_ask {
        println!(
            "Never ask: {}{} (by {})",
            entry.range,
            if entry.note.is_empty() {
                String::new()
            } else {
                format!(" - {}", entry.note)
            },
            entry.signed.by
        );
    }
    let questions = host::records(&p.questions, rules.document_bytes)
        .map_err(anyhow::Error::msg)?
        .iter()
        .filter(|e| e.kind == "question")
        .count();
    println!("Questions sent so far: {questions} (each in the sealed question record)");
    let book = read_book(&p.proposals, rules)?;
    if book.proposals.is_empty() {
        println!("No devices found yet.");
        return Ok(());
    }
    println!("Address | How found | What answered or was listed | Reader that fits | Looks like | Seen | State");
    for proposal in book.proposals.values() {
        let how: Vec<_> = proposal.what.keys().map(|h| h.word()).collect();
        let what: Vec<_> = proposal
            .what
            .iter()
            .map(|(h, w)| format!("{}: {w}", h.word()))
            .collect();
        let readers: Vec<_> = proposal
            .readers
            .iter()
            .map(|(r, why)| format!("{r} ({why})"))
            .collect();
        println!(
            "{} | {} | {} | {} | {} | {} | {}",
            proposal.address,
            how.join(", "),
            what.join("; "),
            if readers.is_empty() {
                "none yet".to_owned()
            } else {
                readers.join("; ")
            },
            proposal.resembles.as_ref().map_or("no confirmed device like it".to_owned(), |r| {
                format!("{} ({})", r.device, r.reason)
            }),
            proposal.seen,
            if proposal.silent_since_ms.is_some() {
                "stopped answering; kept"
            } else {
                "proposal"
            }
        );
    }
    println!(
        "Proposals are never connected here; set one up with `kyubi connections template` and review."
    );
    Ok(())
}
