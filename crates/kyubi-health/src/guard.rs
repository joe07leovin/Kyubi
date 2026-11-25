//! What the guard decides. Each tick it takes the box's measurements and the engines' states,
//! moves each watch (a level counts only after its hold), and then:
//!
//! - while any watch is `short`: sheds one more engine, in the settings' order (deferrable
//!   engines paused first, then essential ones slowed), one per tick so the effect shows;
//! - once every measured watch is back to `ok`: undoes the last shed, one per tick, in reverse.
//!
//! A `keep` engine is never shed. A watch that cannot be measured is said, never read as
//! healthy, and sheds nothing by itself. Every level change and every action is an event.
use crate::settings::Settings;
use crate::watch::{Level, Watch};
use kyubi_engine::{Directive, EngineState};
use std::collections::BTreeMap;

/// The box's measurements at one tick (each may be unmeasurable, with why).
#[derive(Debug, Clone)]
pub struct Measured {
    /// Elapsed time on this box, ms (never a wall clock).
    pub elapsed_ms: u64,
    /// Resident memory, bytes.
    pub memory: Result<f64, String>,
    /// CPU, percent of one core over the window.
    pub cpu: Result<f64, String>,
    /// Free bytes on the log's volume.
    pub disk: Result<f64, String>,
}

/// One thing seen or done, before it is sealed.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The watch, or `shed`.
    pub watch: String,
    /// The level or the action, in words.
    pub said: String,
    /// The value measured, when there was one.
    pub measured: Option<f64>,
}

/// The guard's state.
#[derive(Debug, Clone)]
pub struct Guard {
    settings: Settings,
    memory: Watch,
    cpu: Watch,
    disk: Watch,
    lag: BTreeMap<String, Watch>,
    /// What it shed, oldest first, to undo in reverse.
    shed: Vec<Directive>,
}

fn words(level: &Level) -> String {
    match level {
        Level::Ok => "ok".into(),
        Level::Attention => "attention".into(),
        Level::Short => "short".into(),
        Level::NotMeasured(why) => format!("not measured: {why}"),
    }
}

impl Guard {
    /// A guard with these settings, every watch at `ok`.
    pub fn new(settings: Settings) -> Self {
        let w = settings.watch;
        Self {
            memory: Watch::new(w.memory, true),
            cpu: Watch::new(w.cpu, true),
            disk: Watch::new(w.disk, false),
            lag: BTreeMap::new(),
            shed: Vec::new(),
            settings,
        }
    }

    /// Every watch's level, by name.
    pub fn levels(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::from([
            ("memory".to_owned(), words(self.memory.level())),
            ("cpu".to_owned(), words(self.cpu.level())),
            ("disk".to_owned(), words(self.disk.level())),
        ]);
        for (engine, watch) in &self.lag {
            out.insert(format!("lag:{engine}"), words(watch.level()));
        }
        out
    }

    /// What is shed now, oldest first.
    pub fn shed(&self) -> &[Directive] {
        &self.shed
    }

    /// One tick: what was seen and what the bus should do.
    pub fn tick(&mut self, m: &Measured, engines: &[EngineState]) -> (Vec<Seen>, Vec<Directive>) {
        let mut seen = Vec::new();
        let now = m.elapsed_ms;
        for (name, watch, value) in [
            ("memory", &mut self.memory, &m.memory),
            ("cpu", &mut self.cpu, &m.cpu),
            ("disk", &mut self.disk, &m.disk),
        ] {
            if let Some(level) = watch.observe(value.clone(), now) {
                seen.push(Seen {
                    watch: name.into(),
                    said: words(&level),
                    measured: value.as_ref().ok().copied(),
                });
            }
        }
        for engine in engines {
            let Some(behind) = engine.behind else {
                continue;
            };
            let watch = self
                .lag
                .entry(engine.name.clone())
                .or_insert_with(|| Watch::new(self.settings.watch.lag, true));
            if let Some(level) = watch.observe(Ok(behind as f64), now) {
                seen.push(Seen {
                    watch: format!("lag:{}", engine.name),
                    said: words(&level),
                    measured: Some(behind as f64),
                });
            }
        }
        let levels = [self.memory.level(), self.cpu.level(), self.disk.level()]
            .into_iter()
            .chain(self.lag.values().map(Watch::level));
        let (mut short, mut all_ok) = (false, true);
        for level in levels {
            short |= *level == Level::Short;
            // A watch this box cannot measure neither sheds nor holds a shed back: only measured
            // watches being back decides (else a shed would stay forever where CPU is unmeasured).
            all_ok &= matches!(level, Level::Ok | Level::NotMeasured(_));
        }
        let mut directives = Vec::new();
        if short {
            if let Some(next) = self.next_shed(engines) {
                seen.push(Seen {
                    watch: "shed".into(),
                    said: said(&next),
                    measured: None,
                });
                self.shed.push(next.clone());
                directives.push(next);
            }
        } else if all_ok && let Some(last) = self.shed.pop() {
            let name = match &last {
                Directive::Pause(n) | Directive::Resume(n) | Directive::Slow(n, _) => n.clone(),
            };
            seen.push(Seen {
                watch: "shed".into(),
                said: format!("resumed {name}"),
                measured: None,
            });
            directives.push(Directive::Resume(name));
        }
        (seen, directives)
    }

    /// The next engine to shed: the first class in the order that still has one not shed.
    fn next_shed(&self, engines: &[EngineState]) -> Option<Directive> {
        let done = |name: &str| {
            self.shed
                .iter()
                .any(|d| matches!(d, Directive::Pause(n) | Directive::Slow(n, _) if n == name))
        };
        for class in &self.settings.shed.order {
            let class: kyubi_engine::Class = (*class).into();
            if let Some(engine) = engines
                .iter()
                .find(|e| e.class == class && !done(&e.name) && !e.paused && e.slow <= 1)
            {
                return Some(match class {
                    kyubi_engine::Class::Deferrable => Directive::Pause(engine.name.clone()),
                    _ => Directive::Slow(engine.name.clone(), self.settings.shed.slow_factor),
                });
            }
        }
        None
    }
}

fn said(directive: &Directive) -> String {
    match directive {
        Directive::Pause(n) => format!("paused {n}"),
        Directive::Slow(n, f) => format!("slowed {n} to one step in {f}"),
        Directive::Resume(n) => format!("resumed {n}"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn settings() -> Settings {
        let mut s = Settings::shipped().unwrap();
        for levels in [
            &mut s.watch.memory,
            &mut s.watch.cpu,
            &mut s.watch.disk,
            &mut s.watch.lag,
        ] {
            levels.hold_ms = 100;
        }
        s
    }
    fn state(name: &str, class: kyubi_engine::Class) -> EngineState {
        EngineState {
            name: name.into(),
            class,
            held: 0,
            budget: 1,
            behind: None,
            paused: false,
            slow: 1,
            fault: None,
        }
    }
    fn measured(at: u64, memory: f64) -> Measured {
        Measured {
            elapsed_ms: at,
            memory: Ok(memory),
            cpu: Ok(1.0),
            disk: Ok(1e12),
        }
    }

    #[test]
    fn short_memory_sheds_one_engine_per_tick_in_order_and_recovery_undoes_in_reverse() {
        use kyubi_engine::Class as C;
        let engines = [
            state("collector", C::Keep),
            state("rules", C::Essential),
            state("maths", C::Deferrable),
            state("learning", C::Deferrable),
        ];
        let mut guard = Guard::new(settings());
        let short = 3e9;
        // A spike shorter than the hold sheds nothing.
        assert!(guard.tick(&measured(0, short), &engines).1.is_empty());
        assert!(guard.tick(&measured(50, 1.0), &engines).1.is_empty());
        let mut actions = Vec::new();
        for at in (100..1000).step_by(100) {
            actions.extend(guard.tick(&measured(at, short), &engines).1);
        }
        assert_eq!(
            actions,
            vec![
                Directive::Pause("maths".into()),
                Directive::Pause("learning".into()),
                Directive::Slow("rules".into(), 4),
            ]
        );
        // The collector is never shed, however long it stays short.
        assert!(
            actions
                .iter()
                .all(|d| !format!("{d:?}").contains("collector"))
        );
        // Back to ok (after the hold): undone in reverse, one per tick.
        let mut undone = Vec::new();
        for at in (1000..2000).step_by(100) {
            undone.extend(guard.tick(&measured(at, 1.0), &engines).1);
        }
        assert_eq!(
            undone,
            vec![
                Directive::Resume("rules".into()),
                Directive::Resume("learning".into()),
                Directive::Resume("maths".into()),
            ]
        );
        assert!(guard.shed().is_empty());
    }

    #[test]
    fn a_probe_that_cannot_measure_is_said_and_sheds_nothing() {
        let engines = [state("maths", kyubi_engine::Class::Deferrable)];
        let mut guard = Guard::new(settings());
        let blind = Measured {
            elapsed_ms: 0,
            memory: Err("no /proc".into()),
            cpu: Ok(1.0),
            disk: Ok(1e12),
        };
        let (seen, actions) = guard.tick(&blind, &engines);
        assert!(actions.is_empty());
        assert_eq!(seen[0].said, "not measured: no /proc");
        assert_eq!(guard.levels()["memory"], "not measured: no /proc");
    }

    #[test]
    fn an_engine_falling_behind_is_watched_by_its_own_lag() {
        let mut engines = [state("maths", kyubi_engine::Class::Deferrable)];
        engines[0].behind = Some(1_000_000);
        let mut guard = Guard::new(settings());
        let mut actions = Vec::new();
        for at in (0..400).step_by(100) {
            actions.extend(guard.tick(&measured(at, 1.0), &engines).1);
        }
        assert_eq!(guard.levels()["lag:maths"], "short");
        assert_eq!(actions, vec![Directive::Pause("maths".into())]);
    }
}
