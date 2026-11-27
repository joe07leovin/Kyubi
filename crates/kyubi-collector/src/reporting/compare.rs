//! Value comparison uses the neutral scalar/sample contract, never driver or vendor names.
use super::policy::{Band, Policy};
use kyubi_core::Encoder;
use kyubi_core::{Hash32, PayloadEncoding, RawReading, RunId, ScalarValue, SeqId};

#[derive(Clone, Copy, Debug)]
pub(super) struct State {
    pub value: Hash32,
    pub descriptor: Hash32,
    pub number: Option<ScalarValue>,
    pub scale: Option<(f64, f64, f64)>,
    pub run: RunId,
    pub mono: u64,
    pub last_mono: u64,
    pub seq: SeqId,
    pub finite: bool,
}
fn scalar(e: &mut Encoder, v: ScalarValue) {
    match v {
        ScalarValue::Signed(n) => {
            e.u8(PayloadEncoding::I64Be.code()).i64(n);
        }
        ScalarValue::Unsigned(n) => {
            e.u8(PayloadEncoding::U64Be.code()).u64(n);
        }
        ScalarValue::Float32(n) => {
            e.u8(PayloadEncoding::F32Be.code()).u32(n.to_bits());
        }
        ScalarValue::Float64(n) => {
            e.u8(PayloadEncoding::F64Be.code()).u64(n.to_bits());
        }
        ScalarValue::Boolean(n) => {
            e.u8(PayloadEncoding::Bool.code()).u8(u8::from(n));
        }
    }
}
fn number(v: ScalarValue) -> Option<f64> {
    match v {
        ScalarValue::Signed(n) => Some(n as f64),
        ScalarValue::Unsigned(n) => Some(n as f64),
        ScalarValue::Float32(n) => Some(f64::from(n)),
        ScalarValue::Float64(n) => Some(n),
        ScalarValue::Boolean(_) => None,
    }
}
pub(super) fn capture(policy: &Policy, band: &Band, r: &RawReading, seq: SeqId) -> Option<State> {
    if r.payload.as_bytes().len() > policy.limits.compare_bytes.get() {
        return None;
    }
    let mut value = Encoder::new(b"kyubi/report-value/v1");
    let mut descriptor = Encoder::new(b"kyubi/report-descriptor/v1");
    descriptor
        .u8(r.channel.encoding.code())
        .option_tag(r.source_quality.is_some());
    if let Some(q) = r.source_quality {
        descriptor.u8(q.class.code()).option_tag(q.native.is_some());
        if let Some(n) = q.native {
            descriptor.u32(n);
        }
    }
    let sample = if r.channel.encoding == PayloadEncoding::Json {
        kyubi_adapter_contract::sample_reading::read(r.payload.as_bytes())
    } else {
        None
    };
    let (numeric, scale) = if let Some(sample) = sample {
        descriptor
            .text(&sample.key)
            .option_tag(sample.quality.is_some());
        if let Some(q) = sample.quality {
            descriptor.u8(q);
        }
        descriptor.option_tag(sample.unit.is_some());
        if let Some(unit) = &sample.unit {
            descriptor.text(unit);
        }
        descriptor.u64(sample.status.len() as u64);
        for status in &sample.status {
            descriptor.text(status);
        }
        value.text(sample.value.type_name());
        let numeric = match sample.value {
            kyubi_adapter_contract::sample_reading::Value::Scalar(n) => {
                scalar(&mut value, n);
                Some(n)
            }
            kyubi_adapter_contract::sample_reading::Value::Text(s)
            | kyubi_adapter_contract::sample_reading::Value::Json(s) => {
                value.text(&s);
                None
            }
        };
        (numeric, policy.scale(band, sample.unit.as_deref()))
    } else {
        let numeric = r.channel.encoding.decode_scalar(r.payload.as_bytes());
        if let Some(n) = numeric {
            scalar(&mut value, n);
        } else {
            value.bytes(r.payload.as_bytes());
        }
        (numeric, policy.scale(band, None))
    };
    let finite = numeric.and_then(number).is_none_or(f64::is_finite);
    Some(State {
        value: value.finish(),
        descriptor: descriptor.finish(),
        number: numeric,
        scale,
        run: r.run,
        mono: r.t_mono.get(),
        last_mono: r.t_mono.get(),
        seq,
        finite,
    })
}
impl State {
    pub(super) fn must_seal(&self, next: &Self, band: &Band) -> bool {
        let elapsed = next.mono.checked_sub(self.mono);
        let heartbeat = std::time::Duration::from_millis(band.heartbeat_ms.get()).as_nanos();
        if next.mono < self.last_mono
            || self.run != next.run
            || elapsed.is_none_or(|n| u128::from(n) >= heartbeat)
            || self.descriptor != next.descriptor
            || !self.finite
            || !next.finite
        {
            return true;
        }
        if self.value == next.value {
            return false;
        }
        if band.absolute == 0.0 && band.percent == 0.0 {
            return true;
        }
        let (Some(a), Some(b), Some((scale, offset, absolute))) = (
            self.number.and_then(number),
            next.number.and_then(number),
            self.scale,
        ) else {
            return true;
        };
        // A percentage is one hundredth. The unit pack supplies every engineering conversion.
        const PERCENT_SCALE: f64 = 100.0;
        let threshold = absolute.max((a * scale + offset).abs() * (band.percent / PERCENT_SCALE));
        if !threshold.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return true;
        }
        // Integer differences remain exact, including adjacent u64 values above 2^53.
        let integer = match (self.number, next.number) {
            (Some(ScalarValue::Signed(a)), Some(ScalarValue::Signed(b))) => Some(a.abs_diff(b)),
            (Some(ScalarValue::Unsigned(a)), Some(ScalarValue::Unsigned(b))) => Some(a.abs_diff(b)),
            _ => None,
        };
        if let Some(delta) = integer {
            let in_raw_units = threshold / scale;
            return !in_raw_units.is_finite() || u128::from(delta) > in_raw_units.floor() as u128;
        }
        let delta = (b - a).abs() * scale;
        !delta.is_finite() || delta > threshold
    }
}
