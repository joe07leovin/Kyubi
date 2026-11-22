//! The formula engine's own limits (`config/formula.toml`). Every KPI, unit and window is pack
//! data; these numbers only bound what a pack and a site may ask for.

/// Limits of packs, bindings, history and results.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Largest pack file read.
    pub pack_bytes: usize,
    /// Pack files read at most.
    pub max_packs: usize,
    /// Longest formula expression.
    pub expression_bytes: usize,
    /// Deepest formula expression.
    pub expression_depth: usize,
    /// Work allowed to check one formula when its pack is loaded.
    pub check_cost: usize,
    /// Work allowed to evaluate one formula for one instance and one window.
    pub evaluation_cost: usize,
    /// Longest formula or input name.
    pub name_chars: usize,
    /// Longest title.
    pub title_chars: usize,
    /// Longest gap reason sealed with a result.
    pub reason_chars: usize,
    /// Formulas across all packs.
    pub max_formulas: usize,
    /// Inputs across all packs.
    pub max_inputs: usize,
    /// Instances (machines, lines, sites: names, the engine knows no levels) bound at once.
    pub max_instances: usize,
    /// Members of one instance.
    pub max_members: usize,
    /// Input bindings across all instances.
    pub max_bindings: usize,
    /// Readings and gaps kept per bound input; more in the windows kept makes those windows gaps.
    pub samples_per_input: usize,
    /// Closed windows a late reading or a backfill may still correct.
    pub windows_kept: u32,
    /// Event time past a window's end before it is sealed (late readings still arriving).
    pub settle_ms: i64,
    /// How long a reading is held when an input declares no hold of its own.
    pub hold_ms: i64,
    /// Largest difference between a reading's origin time and its receive time trusted as
    /// event time; beyond it the receive time is used.
    pub source_skew_ms: i64,
    /// Results waiting to be sealed; beyond it a window stays pending and is retried.
    pub max_pending: usize,
    /// Attributes of one instance, and keys a group matches its members on.
    pub max_attributes: usize,
    /// Field filters on one business-record input.
    pub max_filters: usize,
    /// Lines one explanation of a figure gives at most.
    pub explain_items: usize,
}

impl Settings {
    /// Refuses a zero or negative limit, which would refuse everything or nothing.
    ///
    /// # Errors
    /// The first limit that is not positive, by name.
    pub fn check(&self) -> Result<(), String> {
        let counts = [
            ("pack_bytes", self.pack_bytes),
            ("max_packs", self.max_packs),
            ("expression_bytes", self.expression_bytes),
            ("expression_depth", self.expression_depth),
            ("check_cost", self.check_cost),
            ("evaluation_cost", self.evaluation_cost),
            ("name_chars", self.name_chars),
            ("title_chars", self.title_chars),
            ("reason_chars", self.reason_chars),
            ("max_formulas", self.max_formulas),
            ("max_inputs", self.max_inputs),
            ("max_instances", self.max_instances),
            ("max_members", self.max_members),
            ("max_bindings", self.max_bindings),
            ("samples_per_input", self.samples_per_input),
            ("max_pending", self.max_pending),
            ("max_attributes", self.max_attributes),
            ("max_filters", self.max_filters),
            ("explain_items", self.explain_items),
        ];
        if let Some((name, _)) = counts.iter().find(|(_, v)| *v == 0) {
            return Err(format!("{name} must be at least 1"));
        }
        for (name, v) in [
            ("settle_ms", self.settle_ms),
            ("hold_ms", self.hold_ms),
            ("source_skew_ms", self.source_skew_ms),
        ] {
            if v < 0 {
                return Err(format!("{name} must not be negative"));
            }
        }
        Ok(())
    }
}
