//! Core function and hostile-expression cases with independent expected values.
#![expect(clippy::expect_used, reason = "tests name fixture failures")]
use kyubi_rules_contract::rules::{Quality, Value};
use kyubi_rules_engine::evaluate::{self, Evaluated, Sample, View};
use kyubi_rules_lang::{expression, pack::Pack};
use std::collections::BTreeMap;
struct Series {
    points: Vec<(i64, i64)>,
    counter: (i64, i64),
    unknown_at: Option<i64>,
    history_start: Option<i64>,
}
impl View for Series {
    fn history_start(&self) -> Option<i64> {
        self.history_start
    }
    fn value(&self, name: &str, at: i64) -> Evaluated {
        if self.unknown_at == Some(at) {
            return Evaluated::unknown();
        }
        if name == "settings.scale" {
            return Evaluated::good(Value::Integer(if at < 2000 { 2 } else { 3 }, String::new()));
        }
        if name == "condition" {
            return Evaluated::good(Value::Bool(true));
        }
        self.points
            .iter()
            .filter(|(t, _)| *t <= at)
            .max_by_key(|(t, _)| *t)
            .map(|(_, v)| Evaluated::good(Value::Integer(*v, "1".into())))
            .unwrap_or_else(Evaluated::unknown)
    }
    fn samples(&self, name: &str, start: i64, end: i64) -> Vec<Sample> {
        if name != "x" {
            return Vec::new();
        }
        self.points
            .iter()
            .enumerate()
            .filter(|(_, (at, _))| *at >= start && *at <= end)
            .map(|(i, (at, v))| Sample {
                at: *at,
                order: i as u64,
                value: Evaluated::good(Value::Integer(*v, "1".into())),
            })
            .collect()
    }
    fn boundaries(&self, start: i64, end: i64) -> Vec<i64> {
        self.points
            .iter()
            .map(|(t, _)| *t)
            .chain(self.unknown_at)
            .filter(|t| *t >= start && *t <= end)
            .collect()
    }
    fn window(&self, _: &str, at: i64) -> Option<(i64, i64)> {
        Some((0, at))
    }
    fn counter(&self, _: &str) -> Option<(Value, Value)> {
        Some((
            Value::Integer(self.counter.0, "1".into()),
            Value::Integer(self.counter.1, "1".into()),
        ))
    }
    fn state(&self, _: &str, value: &Value) -> Option<String> {
        if let Value::Integer(v, _) = value {
            Some(if *v == 0 { "idle" } else { "active" }.into())
        } else {
            None
        }
    }
}
fn result(text: &str, view: &Series, at: i64) -> Evaluated {
    evaluate::evaluate(
        &expression::parse(text, 4096, 32).expect("expression"),
        view,
        &Pack::parse(
            include_bytes!("../../../rules-packs/default/pack.json"),
            65536,
        )
        .expect("catalogue"),
        at,
        &mut 10000,
    )
    .expect("evaluate")
}
fn numeric(value: Value) -> f64 {
    match value {
        Value::Integer(n, _) => n as f64,
        Value::Quantity(n, _) => n.get(),
        v => panic!("expected number, got {v:?}"),
    }
}
#[test]
fn window_value_change_and_time_weighted_function_table() {
    let view = Series {
        points: vec![(0, 2), (1000, 4), (2000, 6)],
        counter: (100, 10),
        unknown_at: None,
        history_start: None,
    };
    for (text, expected) in [
        ("sum(x,window.w)", 12.0),
        ("mean(x,window.w)", 4.0),
        ("min(x,window.w)", 2.0),
        ("max(x,window.w)", 6.0),
        ("count(x,window.w)", 3.0),
        ("first(x,window.w)", 2.0),
        ("last(x,window.w)", 6.0),
        ("previous(x)", 4.0),
        ("age(x)", 1000.0),
        ("range(x,window.w)", 4.0),
        ("percentile(x,window.w,50)", 4.0),
        ("time_weighted_mean(x,window.w)", 4.0),
        ("integral(x,window.w)", 12.0),
        ("delta(x,window.w)", 4.0),
        ("rate(x,window.w)", 4.0 / 3.0),
        ("rate_of_change(x,window.w)", 2.0),
        ("deviation_from(x,4)", 2.0),
    ] {
        assert!(
            (numeric(result(text, &view, 3000).value) - expected).abs() < 1e-10,
            "{text}"
        );
    }
    assert!(
        (numeric(result("stddev(x,window.w)", &view, 3000).value) - (8.0f64 / 3.0).sqrt()).abs()
            < 1e-10
    );
    assert_eq!(
        result("within(x,5,1)", &view, 3000).value,
        Value::Bool(true)
    );
    assert_eq!(
        result("flatline(x,3s,4)", &view, 3000).value,
        Value::Bool(true)
    );
    assert_eq!(
        result("deadband_changed(x,1)", &view, 3000).value,
        Value::Bool(true)
    );
}
#[test]
fn states_held_gaps_and_settings_use_each_readings_time() {
    let mut view = Series {
        points: vec![(0, 0), (1000, 1), (2000, 0), (3000, 1)],
        counter: (100, 10),
        unknown_at: None,
        history_start: None,
    };
    for (text, expected) in [
        ("time_in(x,'active',window.w)", 2.0),
        ("count_of(x,'active',window.w)", 2.0),
        ("transitions(x,'idle','active',window.w)", 2.0),
        ("mean_time_in(x,'active',window.w)", 1.0),
        ("mean_time_between(x,'active',window.w)", 2.0),
    ] {
        assert_eq!(numeric(result(text, &view, 4000).value), expected, "{text}");
    }
    assert_eq!(
        numeric(result("sum(x * settings.scale,window.w)", &view, 4000).value),
        5.0
    );
    assert_eq!(
        result("held(condition,4s)", &view, 4000).value,
        Value::Bool(true)
    );
    view.unknown_at = Some(2000);
    assert_eq!(
        result("held(condition,4s)", &view, 4000).value,
        Value::Unknown
    );
    assert_eq!(
        result("time_weighted_mean(x,window.w)", &view, 4000).value,
        Value::Unknown
    );
}
#[test]
fn exact_counts_resets_rollovers_empty_windows_and_arithmetic_refusals() {
    let mut view = Series {
        points: vec![(0, 9_007_199_254_740_992), (1000, 9_007_199_254_740_993)],
        counter: (i64::MAX, 10),
        unknown_at: None,
        history_start: None,
    };
    assert_eq!(
        result("delta(x,window.w)", &view, 1000).value,
        Value::Integer(1, "1".into())
    );
    for (points, expected) in [
        (vec![(0, 95), (1000, 5)], Some(10)),
        (vec![(0, 50), (1000, 2)], Some(2)),
        (vec![(0, 20), (1000, 18)], None),
    ] {
        view.points = points;
        view.counter = (100, 10);
        let value = result("delta(x,window.w)", &view, 1000).value;
        assert_eq!(
            value,
            expected
                .map(|n| Value::Integer(n, "1".into()))
                .unwrap_or(Value::Unknown)
        );
    }
    view.points.clear();
    assert_eq!(numeric(result("sum(x,window.w)", &view, 1000).value), 0.0);
    assert_eq!(numeric(result("count(x,window.w)", &view, 1000).value), 0.0);
    for name in ["mean", "min", "max"] {
        assert_eq!(
            result(&format!("{name}(x,window.w)"), &view, 1000).value,
            Value::Unknown
        );
    }
    assert_eq!(result("1 / 0", &view, 1000).value, Value::Unknown);
    assert_eq!(result("1e309", &view, 1000).value, Value::Unknown);
    assert!(expression::parse(&"(".repeat(200), 4096, 32).is_err());
    let names = BTreeMap::new();
    let e = expression::parse("network('secret')", 4096, 32).expect("syntax only");
    assert!(evaluate::check(&e, &names, &Pack::default(), &mut 100).is_err());
    assert_eq!(
        result("true or unknown", &view, 1000).quality,
        Quality::Good
    );
    assert!(result("true or unknown", &view, 1000).complete());
}

#[test]
fn held_since_before_rebuilt_history_stays_unknown_until_proved() {
    let view = Series {
        points: vec![(1000, 1)],
        counter: (100, 10),
        unknown_at: None,
        history_start: Some(1000),
    };
    assert_eq!(result("held(true,2s)", &view, 2000).value, Value::Unknown);
    assert_eq!(
        result("held(true,2s)", &view, 3000).value,
        Value::Bool(true)
    );
}

#[test]
fn compound_units_are_declared_data_and_temporal_functions_keep_dimensions() {
    use evaluate::Type;
    let mut pack = Pack::parse(
        include_bytes!("../../../rules-packs/default/pack.json"),
        65536,
    )
    .expect("pack");
    for (code, dimension, factor, alias) in [
        ("bar.s", "pressure-time", 100000.0, "(bar).(s)"),
        ("bar/s", "pressure-rate", 100000.0, "(bar)/(s)"),
        ("kg", "mass", 1.0, "(kg/h).(s)"),
    ] {
        pack.units.insert(
            code.into(),
            kyubi_rules_lang::pack::Unit {
                dimension: dimension.into(),
                factor,
                offset: 0.0,
                aliases: vec![alias.into()],
                display: None,
            },
        );
    }
    pack.validate().expect("catalogue");
    let names = BTreeMap::from([
        ("pressure".into(), Type::Number("bar".into())),
        ("seconds".into(), Type::Number("s".into())),
        ("mass_rate".into(), Type::Number("kg/h".into())),
    ]);
    for (text, unit) in [
        ("pressure * seconds", "bar.s"),
        ("pressure / seconds", "bar/s"),
        ("mass_rate * seconds", "kg"),
    ] {
        let expression = expression::parse(text, 4096, 32).expect("parse");
        assert_eq!(
            evaluate::check(&expression, &names, &pack, &mut 1000).expect("declared compound"),
            Type::Number(unit.into())
        );
    }
    let incompatible = expression::parse("pressure + seconds", 4096, 32).expect("parse");
    assert!(evaluate::check(&incompatible, &names, &pack, &mut 1000).is_err());
    let view = Series {
        points: vec![(0, 2), (1000, 4), (2000, 6)],
        counter: (100, 10),
        unknown_at: None,
        history_start: None,
    };
    for (text, unit) in [
        ("rate(x,3s)", "/s"),
        ("rate_of_change(x,3s)", "/s"),
        ("integral(x,3s)", "s"),
        ("age(x)", "ms"),
        ("time_in(x,'active',3s)", "s"),
    ] {
        let result = evaluate::evaluate(
            &expression::parse(text, 4096, 32).expect("parse"),
            &view,
            &pack,
            3000,
            &mut 10000,
        )
        .expect("evaluate");
        assert!(
            matches!(result.value,Value::Integer(_,ref u)|Value::Quantity(_,ref u) if u==unit),
            "{text}: {:?}",
            result.value
        );
    }
}
