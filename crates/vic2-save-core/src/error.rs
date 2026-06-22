//! Erros do core. Usa `thiserror` (CLAUDE.md §6). A biblioteca **nunca** usa
//! `unwrap`/`expect`/`panic!`.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("token esperado na posição {pos}")]
    ExpectedToken { pos: usize },

    #[error("valor esperado na posição {pos}")]
    ExpectedValue { pos: usize },

    #[error("fim de arquivo inesperado na posição {pos} (bloco não fechado?)")]
    UnexpectedEof { pos: usize },

    // --- Erros de query/edição (CLAUDE.md §5) ---
    #[error("caminho não encontrado: {path}")]
    PathNotFound { path: String },

    #[error("o alvo do caminho '{path}' não é um escalar")]
    NotAScalar { path: String },

    #[error("não é possível descer: segmento intermediário do caminho '{path}' é um escalar")]
    CannotDescend { path: String },
}
