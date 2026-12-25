#![doc = include_str!("../README.md")]

pub mod antigravity;
pub mod apikey;
pub mod attribution;
mod callback;
pub mod capture;
pub mod child;
pub mod claude;
pub mod codex;
pub mod cursor;
mod device;
pub mod fsx;
pub mod grok;
mod keychain;
mod keyring;
pub mod kimi;
pub mod logbook;
pub mod oauth;
pub mod ops;
pub mod paths;
pub mod pidstart;
pub mod pkce;
pub mod process;
pub mod provider;
mod securestorage;
pub mod session;
pub mod store;
pub mod switches;

pub use provider::{Identity, Login, Provider};
pub use store::{Entry, Store};
