//! `vic2-save-core` — núcleo puro de parse/serialize de saves Clausewitz
//! (Victoria 2), com round-trip **byte-idêntico**.
//!
//! O core é livre de I/O e de encoding (CLAUDE.md §6): recebe e devolve `&[u8]` /
//! `Vec<u8>` e trabalha de forma encoding-agnóstica (CP1252 é tratado só nas
//! bordas — CLI/GUI). Compila para `wasm32-unknown-unknown`.
//!
//! ```
//! let bytes = b"date=\"1836.1.1\"\r\nplayer=\"ENG\"\r\n";
//! let save = vic2_save_core::parse(bytes).unwrap();
//! let out = vic2_save_core::serialize(&save);
//! assert_eq!(&out, bytes); // round-trip byte-idêntico
//! ```

#![forbid(unsafe_code)]

pub mod ast;
pub mod error;
mod lexer;
mod parser;
pub mod query;
mod serialize;

pub use ast::{Block, Item, Key, Save, Scalar, ScalarKind, Value};
pub use error::{Error, Result};

/// Faz o parse de um save Clausewitz a partir de bytes brutos.
pub fn parse(input: &[u8]) -> Result<Save> {
    parser::parse(input)
}

/// Reserializa o save inteiro para bytes. Byte-idêntico à entrada se nada foi
/// editado.
pub fn serialize(save: &Save) -> Vec<u8> {
    serialize::serialize(save)
}

/// Serializa apenas um `Value` (útil para CLI `get`).
pub fn serialize_value(value: &Value) -> Vec<u8> {
    serialize::serialize_value(value)
}
