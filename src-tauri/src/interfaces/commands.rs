/// Verifica que o frontend fala com o backend.
///
/// Camada `interfaces`: fina, sem lógica de negócio. A lógica vive em
/// `application`, chamada a partir daqui quando existirem providers reais.
#[tauri::command]
pub fn check_backend() -> String {
    "backend ligado (Rust + Tauri)".to_string()
}