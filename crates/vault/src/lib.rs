//! Cliente mínimo do OpenBao: AppRole e KV v2, por padrão no mount `segredos/`.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use reqwest::{Method, Response, StatusCode};
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// O motivo nunca inclui corpo de resposta, token ou valor.
#[derive(Debug)]
pub struct Erro(pub String);

pub struct Cofre {
    endereco: String,
    mount: &'static str,
    role_id: PathBuf,
    secret_id: PathBuf,
    http: reqwest::Client,
    token: Mutex<Option<(String, Instant)>>,
}

fn rede(e: reqwest::Error) -> Erro {
    Erro(format!("cofre inacessível: {}", e.without_url()))
}

fn conferir(r: Response) -> Result<Response, Erro> {
    if r.status().is_success() {
        Ok(r)
    } else {
        Err(Erro(format!("cofre respondeu {}", r.status().as_u16())))
    }
}

impl Cofre {
    /// `role_id` e `secret_id` são arquivos, relidos a cada entrada: `iniciar-cofre.sh`
    /// pode gravá-los com o processo já de pé.
    pub fn novo(endereco: impl Into<String>, role_id: PathBuf, secret_id: PathBuf) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .expect("cliente HTTP");
        Cofre {
            endereco: endereco.into(),
            mount: "segredos",
            role_id,
            secret_id,
            http,
            token: Mutex::new(None),
        }
    }

    /// O mesmo cliente em outro mount KV v2.
    pub fn no_mount(mut self, mount: &'static str) -> Self {
        self.mount = mount;
        self
    }

    fn credencial(arquivo: &PathBuf) -> Result<String, Erro> {
        let texto = std::fs::read_to_string(arquivo).unwrap_or_default();
        let texto = texto.trim();
        if texto.is_empty() {
            return Err(Erro("cofre sem credencial AppRole".into()));
        }
        Ok(texto.to_string())
    }

    /// Erro se não há credencial ou o cofre não está inicializado, aberto e ativo.
    pub async fn disponivel(&self) -> Result<(), Erro> {
        Self::credencial(&self.role_id)?;
        Self::credencial(&self.secret_id)?;
        let url = format!("{}/v1/sys/health", self.endereco);
        conferir(self.http.get(url).send().await.map_err(rede)?).map(drop)
    }

    /// Token em uso, ou um novo pelo AppRole. A política não permite renovar: entra de novo
    /// quando passa de 80% da validade.
    async fn token(&self, novo: bool) -> Result<String, Erro> {
        let mut atual = self.token.lock().await;
        if let Some((t, ate)) = atual.as_ref()
            && !novo
            && Instant::now() < *ate
        {
            return Ok(t.clone());
        }
        let corpo = json!({
            "role_id": Self::credencial(&self.role_id)?,
            "secret_id": Self::credencial(&self.secret_id)?,
        });
        let url = format!("{}/v1/auth/approle/login", self.endereco);
        let resposta = conferir(
            self.http
                .post(url)
                .json(&corpo)
                .send()
                .await
                .map_err(rede)?,
        )?;
        let v: Value = resposta.json().await.map_err(rede)?;
        let token = v["auth"]["client_token"]
            .as_str()
            .ok_or_else(|| Erro("cofre sem token".into()))?;
        let validade = v["auth"]["lease_duration"].as_u64().unwrap_or(0);
        *atual = Some((
            token.to_string(),
            Instant::now() + Duration::from_secs(validade * 4 / 5),
        ));
        Ok(token.to_string())
    }

    async fn pedir(
        &self,
        metodo: Method,
        caminho: &str,
        corpo: Option<Value>,
    ) -> Result<Value, Erro> {
        let valido = caminho.split('/').all(|parte| {
            !parte.is_empty()
                && parte
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        });
        if !valido {
            return Err(Erro("caminho inválido".into()));
        }
        let url = format!("{}/v1/{}/data/{caminho}", self.endereco, self.mount);
        let mut novo = false;
        loop {
            let mut pedido = self
                .http
                .request(metodo.clone(), &url)
                .header("X-Vault-Token", self.token(novo).await?);
            if let Some(corpo) = &corpo {
                pedido = pedido.json(corpo);
            }
            let resposta = pedido.send().await.map_err(rede)?;
            // Token revogado ou expirado antes da hora: uma única entrada nova.
            if resposta.status() == StatusCode::FORBIDDEN && !novo {
                novo = true;
                continue;
            }
            return conferir(resposta)?.json().await.map_err(rede);
        }
    }

    pub async fn gravar(&self, caminho: &str, valor: &str) -> Result<(), Erro> {
        let corpo = json!({ "data": { "valor": valor } });
        self.pedir(Method::POST, caminho, Some(corpo))
            .await
            .map(drop)
    }

    pub async fn ler(&self, caminho: &str) -> Result<String, Erro> {
        let v = self.pedir(Method::GET, caminho, None).await?;
        let valor = v["data"]["data"]["valor"].as_str();
        valor
            .map(str::to_string)
            .ok_or_else(|| Erro("segredo sem valor no cofre".into()))
    }
}

#[cfg(test)]
impl Cofre {
    async fn estragar_token(&self) {
        *self.token.lock().await = Some((
            "token-invalido".into(),
            Instant::now() + Duration::from_secs(600),
        ));
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn cofre(endereco: &str) -> Cofre {
        let dir = PathBuf::from(std::env::var("TESTE_BAO_DIR").unwrap_or_default());
        Cofre::novo(endereco, dir.join("role_id"), dir.join("secret_id"))
    }

    #[tokio::test]
    async fn sem_servidor_ou_sem_credencial_devolve_erro() {
        let c = Cofre::novo(
            "http://127.0.0.1:1",
            "/nao/existe".into(),
            "/nao/existe".into(),
        );
        assert!(c.disponivel().await.is_err());
        assert!(c.gravar("x", "y").await.is_err());
        assert!(c.ler("x").await.is_err());
    }

    #[tokio::test]
    #[ignore = "precisa de testes/api.sh"]
    async fn grava_le_e_entra_de_novo_quando_o_token_e_revogado() {
        let c = cofre(&std::env::var("TESTE_BAO").unwrap());
        c.disponivel().await.unwrap();
        c.gravar("cliente/a", "valor \"com\" aspas e é")
            .await
            .unwrap();
        assert_eq!(c.ler("cliente/a").await.unwrap(), "valor \"com\" aspas e é");
        assert!(c.ler("cliente/nao-existe").await.is_err());
        c.estragar_token().await;
        assert_eq!(c.ler("cliente/a").await.unwrap(), "valor \"com\" aspas e é");
        // Caminho não escapa do mount.
        assert!(c.gravar("../sys/x", "y").await.is_err());
    }
}
