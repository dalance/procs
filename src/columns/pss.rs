use crate::process::ProcessInfo;
use crate::util::bytify;
use crate::{Column, column_default};
use std::cmp;
use std::collections::HashMap;
use std::fmt;

// The numeric column macro uses Display for the unquoted JSON value.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Bytes(Option<u64>);

impl fmt::Display for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(n) => write!(f, "{n}"),
            None => f.write_str("null"),
        }
    }
}

pub struct Pss {
    header: String,
    unit: String,
    fmt_contents: HashMap<i32, String>,
    raw_contents: HashMap<i32, Bytes>,
    width: usize,
    swap: bool,
}

impl Pss {
    pub fn new(header: Option<String>, swap: bool) -> Self {
        Self {
            header: header.unwrap_or_else(|| if swap { "PSSWP" } else { "PSS" }.into()),
            unit: "[bytes]".into(),
            fmt_contents: HashMap::new(),
            raw_contents: HashMap::new(),
            width: 0,
            swap,
        }
    }
}

impl Column for Pss {
    fn add(&mut self, proc: &ProcessInfo) {
        let rollup = proc.rollup();
        let bytes = if self.swap {
            rollup.swap_pss
        } else {
            rollup.pss
        };
        self.fmt_contents
            .insert(proc.pid, bytes.map(bytify).unwrap_or_default());
        self.raw_contents.insert(proc.pid, Bytes(bytes));
    }

    column_default!(Bytes, true);
}
