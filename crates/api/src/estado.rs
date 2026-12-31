//! Estado compartilhado da API.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};

use lastro_vault::Cofre;
use sqlx::PgPool;

use crate::{
    identidade::{Endereco, Modo},
    ldap::Diretorio,
    sessao::Sessao,
    vetores::Modelo,
};

/// Conta local única. `hash` é uma string PHC Argon2id.
pub struct ContaLocal {
    pub login: String,
    pub hash: String,
}

pub struct Config {
    /// Conectado como `lastro_app`.
    pub pool: PgPool,
    pub cofre: Cofre,
    /// `None`: só a conta local entra.
    pub diretorio: Option<Arc<dyn Diretorio>>,
    pub local: Option<ContaLocal>,
    pub chave_hmac: Vec<u8>,
    pub grupo_acesso: String,
    pub grupo_admin: String,
    pub modo: Modo,
    pub endereco: Endereco,
    /// Código de instalação, pedido no primeiro acesso fora de loopback.
    pub codigo: Option<String>,
    /// `None`: memória só por texto.
    pub modelo: Option<Modelo>,
    /// Endereço do conversor de livros e maior arquivo aceito, em bytes.
    pub conversor: String,
    pub livro_max: u64,
}

pub struct Estado {
    pub cfg: Config,
    pub(crate) sessoes: Mutex<HashMap<String, Sessao>>,
    pub(crate) tentativas: Mutex<HashMap<String, Vec<Instant>>>,
    /// Recusas do filtro de senhas por usuário.
    pub(crate) recusas: Mutex<HashMap<i64, Vec<Instant>>>,
    /// Pedidos por token, no último minuto.
    pub(crate) pedidos: Mutex<HashMap<i64, Vec<Instant>>>,
    /// Escritas por IA, na última hora.
    // shortcut: em memória; reiniciar zera a contagem.
    pub(crate) escritas: Mutex<HashMap<i64, Vec<Instant>>>,
    /// Conversões de livro em andamento.
    pub(crate) importacoes: crate::importacoes::Fila,
}

impl Estado {
    pub fn novo(cfg: Config) -> Self {
        Estado {
            cfg,
            sessoes: Default::default(),
            tentativas: Default::default(),
            recusas: Default::default(),
            pedidos: Default::default(),
            escritas: Default::default(),
            importacoes: Default::default(),
        }
    }
}
