//! CLI do editor (`vic2`). Faz o I/O e o encoding CP1252 (CLAUDE.md §6) e delega
//! parse/serialize/edição ao `vic2-save-core`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use encoding_rs::WINDOWS_1252;
use vic2_save_core::{parse, query, serialize, serialize_value, Value};

#[derive(Parser)]
#[command(
    name = "vic2",
    version,
    about = "Editor de saves do Victoria 2 (formato Clausewitz)."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Faz o parse e prova o round-trip byte-idêntico (o "canário" — CLAUDE.md §2).
    Validate {
        /// Caminho do save `.v2`.
        file: PathBuf,
    },
    /// Verifica que o arquivo já está byte-idêntico ao seu round-trip.
    ///
    /// Este editor nunca reformata (diff mínimo): só `--check` faz sentido.
    Fmt {
        file: PathBuf,
        /// Verifica sem escrever; sai com código != 0 se houver diferença.
        #[arg(long)]
        check: bool,
    },
    /// Lê o valor em `<path>` (ex.: `ENG.capital`, `diplomacy.alliance[3].second`).
    Get { file: PathBuf, path: String },
    /// Edita o escalar em `<path>` e grava em `-o <output>` (não sobrescreve a entrada).
    ///
    /// `<value>` são os bytes do novo token; inclua aspas para strings (ex.: '"ENG"').
    Set {
        file: PathBuf,
        path: String,
        value: String,
        #[arg(short, long)]
        output: PathBuf,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("erro: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode> {
    match Cli::parse().cmd {
        Cmd::Validate { file } => cmd_validate(&file),
        Cmd::Fmt { file, check } => cmd_fmt(&file, check),
        Cmd::Get { file, path } => cmd_get(&file, &path),
        Cmd::Set {
            file,
            path,
            value,
            output,
        } => cmd_set(&file, &path, &value, &output),
    }
}

fn read(file: &Path) -> Result<Vec<u8>> {
    std::fs::read(file).with_context(|| format!("lendo {}", file.display()))
}

/// Decodifica bytes CP1252 para exibição no terminal.
fn cp1252_to_string(bytes: &[u8]) -> String {
    WINDOWS_1252.decode(bytes).0.into_owned()
}

fn cmd_validate(file: &Path) -> Result<ExitCode> {
    let bytes = read(file)?;
    let save = parse(&bytes).context("parse falhou")?;
    let out = serialize(&save);
    if out == bytes {
        println!(
            "OK: parse + serialize byte-idêntico ({} bytes, {} itens de topo)",
            bytes.len(),
            save.root.items.len()
        );
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("FALHA: round-trip NÃO byte-idêntico (regressão no parser/serializer)");
        Ok(ExitCode::FAILURE)
    }
}

fn cmd_fmt(file: &Path, check: bool) -> Result<ExitCode> {
    if !check {
        bail!("este editor não reformata (diff mínimo). Use `vic2 fmt --check <file>`.");
    }
    let bytes = read(file)?;
    let save = parse(&bytes).context("parse falhou")?;
    if serialize(&save) == bytes {
        println!("OK: byte-idêntico");
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("DIFERENTE: o round-trip não bate (bug — não deveria acontecer)");
        Ok(ExitCode::FAILURE)
    }
}

fn cmd_get(file: &Path, path: &str) -> Result<ExitCode> {
    let bytes = read(file)?;
    let save = parse(&bytes).context("parse falhou")?;
    let value = query::get(&save.root, path)?;
    match value {
        Value::Scalar(s) => println!("{}", cp1252_to_string(s.as_bytes())),
        Value::Block(_) => println!("{}", cp1252_to_string(&serialize_value(value))),
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_set(file: &Path, path: &str, value: &str, output: &Path) -> Result<ExitCode> {
    let bytes = read(file)?;
    let mut save = parse(&bytes).context("parse falhou")?;

    // Re-encode o novo valor para CP1252 (borda de I/O).
    let (raw, _, had_unmappable) = WINDOWS_1252.encode(value);
    if had_unmappable {
        bail!("o valor contém caracteres fora de Windows-1252");
    }
    query::set_scalar(&mut save.root, path, &raw)?;

    let out = serialize(&save);
    // Segurança: o resultado deve reparsear sem erro antes de gravar.
    parse(&out).context("o save editado não reparseia — abortando para não corromper")?;
    std::fs::write(output, &out).with_context(|| format!("gravando {}", output.display()))?;
    println!("OK: {} gravado ({} bytes)", output.display(), out.len());
    Ok(ExitCode::SUCCESS)
}
