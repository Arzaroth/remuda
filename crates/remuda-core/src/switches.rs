use crate::fsx::{read_record, write_record};
use crate::store::Store;
use std::{collections::BTreeMap, path::PathBuf};

fn switches_path(store: &Store) -> PathBuf {
    store.root().join(".last-switch.json")
}

pub fn switches(store: &Store) -> BTreeMap<String, i64> {
    read_record(&switches_path(store)).unwrap_or_default()
}

pub fn switched(store: &Store, provider: &str, at: i64) {
    let mut all = switches(store);
    all.insert(provider.to_owned(), at);
    write_record(&switches_path(store), &all, "when this switch happened");
}
