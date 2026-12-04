use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferResult {
    /// Títulos das faixas adicionadas no destino.
    pub added: Vec<String>,
    /// Títulos das faixas que já estavam no destino (não duplicadas).
    pub skipped: Vec<String>,
    /// Títulos das faixas que falharam, com o motivo.
    pub failed: Vec<String>,
}
