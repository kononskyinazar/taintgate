use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Source {
    User,
    Trusted { tool: String, field: String },
    Untrusted { tool: String, field: String, record_id: String },
    Approved { token_id: String },
    /// An LLM chose this value after reading untrusted data. Never counts as trusted.
    ControlUntrusted,
}

#[derive(Debug, Clone)]
pub struct Labeled<T> {
    pub(crate) value: T,
    pub(crate) sources: SmallVec<[Source; 4]>,
}

/// Read-only outside gate-core: only the interpreter labels values, so nothing else can relabel one.
impl<T> Labeled<T> {
    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    pub(crate) fn combine<U, R>(self, other: Labeled<U>, f: impl FnOnce(T, U) -> R) -> Labeled<R> {
        let l = self.taint(&other.sources);
        Labeled { value: f(l.value, other.value), sources: l.sources }
    }

    pub(crate) fn taint(mut self, by: &[Source]) -> Self {
        for s in by {
            if !self.sources.contains(s) {
                self.sources.push(s.clone());
            }
        }
        self
    }

    pub(crate) fn map<R>(self, f: impl FnOnce(T) -> R) -> Labeled<R> {
        Labeled { value: f(self.value), sources: self.sources }
    }
}

#[cfg(test)]
mod labels {
    use super::*;

    fn lab<T>(value: T, sources: &[Source]) -> Labeled<T> {
        Labeled { value, sources: sources.iter().cloned().collect() }
    }

    fn untrusted(n: usize) -> Source {
        Source::Untrusted { tool: "t".into(), field: "f".into(), record_id: n.to_string() }
    }

    #[test]
    fn labels_union_keeps_both_and_dedupes() {
        let a = lab(1, &[Source::User, untrusted(1)]);
        let b = lab(2, &[untrusted(1), untrusted(2)]);
        let c = a.combine(b, |x, y| x + y);
        assert_eq!(c.value, 3);
        assert_eq!(c.sources.as_slice(), [Source::User, untrusted(1), untrusted(2)]);
    }

    #[test]
    fn labels_union_spills_past_four() {
        let a = lab("a", &(0..4).map(untrusted).collect::<Vec<_>>());
        let b = lab("b", &(2..8).map(untrusted).collect::<Vec<_>>());
        let c = a.combine(b, |x, y| format!("{x}{y}"));
        assert_eq!(c.sources.as_slice(), (0..8).map(untrusted).collect::<Vec<_>>());
    }
}
