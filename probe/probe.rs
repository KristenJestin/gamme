//! Where the time of a key goes, for a measure that is never merged.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

type Spent = BTreeMap<&'static str, (u32, Duration)>;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static KEY: RefCell<Spent> = RefCell::default();
    static KEYS: RefCell<Vec<Spent>> = RefCell::default();
}

pub struct Span(&'static str, Option<Instant>);

pub fn span(name: &'static str) -> Span {
    Span(name, ON.get().then(Instant::now))
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(began) = self.1 {
            let took = began.elapsed();
            KEY.with_borrow_mut(|key| {
                let spent = key.entry(self.0).or_default();
                spent.0 += 1;
                spent.1 += took;
            });
        }
    }
}

/// One key, from here to [`end`].
#[allow(dead_code)]
pub fn begin() {
    KEY.with_borrow_mut(BTreeMap::clear);
    ON.set(true);
}

#[allow(dead_code)]
pub fn end() {
    ON.set(false);
    let key = KEY.with_borrow_mut(std::mem::take);
    KEYS.with_borrow_mut(|keys| keys.push(key));
}

/// What was counted until now is let go: the first keys.
#[allow(dead_code)]
pub fn forget() {
    KEYS.with_borrow_mut(Vec::clear);
}

#[allow(dead_code)]
pub fn say(scene: &str) {
    let keys = KEYS.with_borrow_mut(std::mem::take);
    let names: std::collections::BTreeSet<_> = keys.iter().flat_map(|key| key.keys()).collect();
    for name in names {
        let mut took: Vec<f64> = Vec::new();
        let mut calls = 0;
        for key in &keys {
            let (count, spent) = key.get(*name).copied().unwrap_or_default();
            calls += count;
            took.push(spent.as_secs_f64() * 1e3);
        }
        took.sort_by(f64::total_cmp);
        let mean = took.iter().sum::<f64>() / took.len() as f64;
        eprintln!(
            "PROBE|{scene}|{name}|{:.4}|{mean:.4}|{:.4}|{:.2}",
            took[took.len() / 2],
            took[took.len() * 95 / 100],
            f64::from(calls) / took.len() as f64,
        );
    }
}
