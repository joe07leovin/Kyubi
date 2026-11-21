//! Deterministic evaluator regression scenarios.
use kyubi_rules_contract::rules::Truth;
use kyubi_rules_engine::logic;
#[test]
fn every_kleene_truth_table_and_threshold() {
    let states = [Truth::False, Truth::True, Truth::Unknown];
    let and = [
        [Truth::False, Truth::False, Truth::False],
        [Truth::False, Truth::True, Truth::Unknown],
        [Truth::False, Truth::Unknown, Truth::Unknown],
    ];
    let or = [
        [Truth::False, Truth::True, Truth::Unknown],
        [Truth::True, Truth::True, Truth::True],
        [Truth::Unknown, Truth::True, Truth::Unknown],
    ];
    let xor = [
        [Truth::False, Truth::True, Truth::Unknown],
        [Truth::True, Truth::False, Truth::Unknown],
        [Truth::Unknown, Truth::Unknown, Truth::Unknown],
    ];
    for (i, a) in states.into_iter().enumerate() {
        assert_eq!(logic::not(a), states[[1, 0, 2][i]]);
        for (j, b) in states.into_iter().enumerate() {
            assert_eq!(logic::and(a, b), and[i][j]);
            assert_eq!(logic::or(a, b), or[i][j]);
            assert_eq!(logic::xor(a, b), xor[i][j]);
        }
    }
    for a in states {
        for b in states {
            for c in states {
                for n in 0..=4 {
                    let values = [a, b, c];
                    let possible = values.map(|v| {
                        if v == Truth::Unknown {
                            vec![false, true]
                        } else {
                            vec![v == Truth::True]
                        }
                    });
                    let mut outcomes = Vec::new();
                    for a in &possible[0] {
                        for b in &possible[1] {
                            for c in &possible[2] {
                                outcomes.push([a, b, c].into_iter().filter(|v| **v).count() >= n);
                            }
                        }
                    }
                    let expected = if outcomes.iter().all(|v| *v) {
                        Truth::True
                    } else if outcomes.iter().all(|v| !*v) {
                        Truth::False
                    } else {
                        Truth::Unknown
                    };
                    assert_eq!(logic::at_least(n, values), expected);
                }
            }
        }
    }
}
