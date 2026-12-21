//! The fixture crate.
mod util;
pub mod net;

use serde::Serialize;

/// Where things are kept.
#[derive(Serialize)]
pub struct Store {
    items: Vec<String>,
}

impl Store {
    pub fn open() -> Store {
        helper();
        util::clean();
        Store { items: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}

pub trait Greet {
    fn hi(&self) -> String;
}

fn helper() {}
