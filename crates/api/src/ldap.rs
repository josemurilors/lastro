//! Diretório de pessoas (AD por LDAPS).

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use ldap3::{Ldap, LdapConnAsync, LdapConnSettings, LdapError, Scope, SearchEntry, ldap_escape};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};

pub type Futuro<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct Pessoa {
    /// `objectGUID` no formato de texto de UUID.
    pub guid: String,
    pub login: String,
    pub nome: String,
    pub ativo: bool,
    /// `sAMAccountName` dos grupos, inclusive os aninhados.
    pub grupos: Vec<String>,
    /// `objectGUID` desses grupos: o que vale para vincular equipes.
    pub grupos_guid: Vec<String>,
}

/// Um grupo do diretório, como o Administrador o confere antes de vincular.
#[derive(Debug, Clone)]
pub struct GrupoAd {
    pub guid: String,
    /// Onde está no diretório (DN).
    pub local: String,
}

#[derive(Debug)]
pub enum ErroAd {
    Credenciais,
    Indisponivel(String),
}

pub type Conferidas = Vec<Result<Option<Pessoa>, ErroAd>>;

pub trait Diretorio: Send + Sync {
    /// Só devolve a pessoa se a senha confere e a conta está ativa.
    fn autenticar<'a>(
        &'a self,
        login: &'a str,
        senha: &'a str,
    ) -> Futuro<'a, Result<Pessoa, ErroAd>>;

    /// Uma resposta por guid, na mesma ordem; `None` se a conta não existe. O erro de fora é da
    /// conexão e invalida a rodada; o de dentro, só daquela pessoa.
    fn conferir<'a>(&'a self, guids: &'a [String]) -> Futuro<'a, Result<Conferidas, ErroAd>>;

    /// O grupo com esse `sAMAccountName`, se houver exatamente um.
    fn grupo<'a>(&'a self, nome: &'a str) -> Futuro<'a, Result<Option<GrupoAd>, ErroAd>>;
}

/// AD por LDAPS, sempre verificando o certificado.
pub struct ActiveDirectory {
    url: String,
    base: String,
    conta: String,
    senha: String,
    tls: Arc<ClientConfig>,
}

const PRAZO: Duration = Duration::from_secs(5);
const ATRIBUTOS: [&str; 4] = [
    "objectGUID",
    "sAMAccountName",
    "displayName",
    "userAccountControl",
];

fn fora(e: LdapError) -> ErroAd {
    ErroAd::Indisponivel(e.to_string())
}

/// `objectGUID` em texto. O AD guarda os três primeiros grupos em little-endian.
fn guid_texto(b: &[u8]) -> Option<String> {
    let b: &[u8; 16] = b.try_into().ok()?;
    let hex = |ordem: &[usize]| {
        ordem
            .iter()
            .map(|&i| format!("{:02x}", b[i]))
            .collect::<String>()
    };
    Some(format!(
        "{}-{}-{}-{}-{}",
        hex(&[3, 2, 1, 0]),
        hex(&[5, 4]),
        hex(&[7, 6]),
        hex(&[8, 9]),
        hex(&[10, 11, 12, 13, 14, 15])
    ))
}

/// Guid binário que por acaso é UTF-8 válido cai em `attrs`.
fn guid_de(e: &mut SearchEntry) -> Option<String> {
    let bytes = e.bin_attrs.remove("objectGUID").and_then(|mut v| v.pop());
    bytes
        .or_else(|| {
            let texto = e.attrs.remove("objectGUID").and_then(|mut v| v.pop());
            texto.map(String::into_bytes)
        })
        .and_then(|b| guid_texto(&b))
}

/// Valor de filtro `\xx\xx…` para procurar pelo guid.
fn guid_filtro(texto: &str) -> Option<String> {
    let hex: String = texto.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let b: Vec<u8> = (0..16)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0))
        .collect();
    let ordem = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
    Some(ordem.iter().map(|&i| format!("\\{:02x}", b[i])).collect())
}

impl ActiveDirectory {
    /// `ca_pem` vazio usa as autoridades do sistema. Recusa `ldap://`: a senha iria em claro.
    pub fn novo(
        url: String,
        base: String,
        conta: String,
        senha: String,
        ca_pem: &str,
    ) -> Result<Self, String> {
        if !url.starts_with("ldaps://") {
            return Err("LDAP_URL precisa começar com ldaps://".into());
        }
        let mut raizes = RootCertStore::empty();
        if ca_pem.is_empty() {
            raizes.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        } else {
            for cert in CertificateDer::pem_slice_iter(ca_pem.as_bytes()) {
                raizes
                    .add(cert.map_err(|e| format!("ldap_ca: {e}"))?)
                    .map_err(|e| format!("ldap_ca: {e}"))?;
            }
        }
        if raizes.is_empty() {
            return Err("nenhuma autoridade certificadora para o LDAPS".into());
        }
        let provedor = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = ClientConfig::builder_with_provider(provedor)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(raizes)
            .with_no_client_auth();
        Ok(ActiveDirectory {
            url,
            base,
            conta,
            senha,
            tls: Arc::new(tls),
        })
    }

    async fn conectar(&self) -> Result<Ldap, ErroAd> {
        let ajustes = LdapConnSettings::new()
            .set_conn_timeout(PRAZO)
            .set_config(self.tls.clone());
        let (conexao, ldap) = LdapConnAsync::with_settings(ajustes, &self.url)
            .await
            .map_err(fora)?;
        ldap3::drive!(conexao);
        Ok(ldap)
    }

    async fn conectar_servico(&self) -> Result<Ldap, ErroAd> {
        let mut ldap = self.conectar().await?;
        ldap.with_timeout(PRAZO)
            .simple_bind(&self.conta, &self.senha)
            .await
            .map_err(fora)?
            .success()
            .map_err(fora)?;
        Ok(ldap)
    }

    async fn procurar(
        &self,
        ldap: &mut Ldap,
        filtro: &str,
        atributos: &[&str],
    ) -> Result<Vec<SearchEntry>, ErroAd> {
        let (entradas, _) = ldap
            .with_timeout(PRAZO)
            .search(&self.base, Scope::Subtree, filtro, atributos)
            .await
            .map_err(fora)?
            .success()
            .map_err(fora)?;
        Ok(entradas
            .into_iter()
            .filter(|e| !e.is_ref())
            .map(SearchEntry::construct)
            .collect())
    }

    /// DN e dados da única conta que casa com o filtro.
    async fn pessoa(
        &self,
        ldap: &mut Ldap,
        filtro: &str,
    ) -> Result<Option<(String, Pessoa)>, ErroAd> {
        let filtro = format!("(&(objectCategory=person)(objectClass=user){filtro})");
        let mut achadas = self.procurar(ldap, &filtro, &ATRIBUTOS).await?;
        let Some(mut e) = achadas.pop().filter(|_| achadas.is_empty()) else {
            return Ok(None);
        };
        let mut texto = |nome: &str| e.attrs.remove(nome).and_then(|mut v| v.pop());
        let login = texto("sAMAccountName");
        let nome = texto("displayName");
        let controle = texto("userAccountControl").and_then(|v| v.parse::<u32>().ok());
        // Guid binário que por acaso é UTF-8 válido cai em `attrs`.
        let guid = guid_de(&mut e);
        let (Some(login), Some(guid), Some(controle)) = (login, guid, controle) else {
            return Err(ErroAd::Indisponivel(
                "conta sem os atributos esperados".into(),
            ));
        };
        let nome = nome.unwrap_or_else(|| login.clone());
        let ativo = controle & 2 == 0; // ACCOUNTDISABLE
        Ok(Some((
            e.dn,
            Pessoa {
                guid,
                login,
                nome,
                ativo,
                grupos: Vec::new(),
                grupos_guid: Vec::new(),
            },
        )))
    }

    /// Nomes e identificadores dos grupos da pessoa.
    async fn conferida(&self, ldap: &mut Ldap, guid: &str) -> Result<Option<Pessoa>, ErroAd> {
        let valor =
            guid_filtro(guid).ok_or_else(|| ErroAd::Indisponivel("guid inválido".into()))?;
        let achada = self.pessoa(ldap, &format!("(objectGUID={valor})")).await?;
        Ok(match achada {
            Some((dn, mut p)) => {
                (p.grupos, p.grupos_guid) = self.grupos(ldap, &dn).await?;
                Some(p)
            }
            None => None,
        })
    }

    /// Nomes e identificadores dos grupos da pessoa.
    async fn grupos(
        &self,
        ldap: &mut Ldap,
        dn: &str,
    ) -> Result<(Vec<String>, Vec<String>), ErroAd> {
        // Regra LDAP_MATCHING_RULE_IN_CHAIN: inclui grupos aninhados.
        let filtro = format!(
            "(&(objectClass=group)(member:1.2.840.113556.1.4.1941:={}))",
            ldap_escape(dn)
        );
        let grupos = self
            .procurar(ldap, &filtro, &["sAMAccountName", "objectGUID"])
            .await?;
        let (mut nomes, mut guids) = (Vec::new(), Vec::new());
        for mut g in grupos {
            guids.extend(guid_de(&mut g));
            nomes.extend(g.attrs.remove("sAMAccountName").and_then(|mut v| v.pop()));
        }
        Ok((nomes, guids))
    }
}

impl Diretorio for ActiveDirectory {
    fn autenticar<'a>(
        &'a self,
        login: &'a str,
        senha: &'a str,
    ) -> Futuro<'a, Result<Pessoa, ErroAd>> {
        Box::pin(async move {
            if senha.is_empty() {
                return Err(ErroAd::Credenciais);
            }
            let mut ldap = self.conectar_servico().await?;
            let filtro = format!("(sAMAccountName={})", ldap_escape(login));
            let achada = self.pessoa(&mut ldap, &filtro).await?;
            let Some((dn, mut pessoa)) = achada.filter(|(_, p)| p.ativo) else {
                return Err(ErroAd::Credenciais);
            };
            let mut outra = self.conectar().await?;
            let r = outra
                .with_timeout(PRAZO)
                .simple_bind(&dn, senha)
                .await
                .map_err(fora)?;
            match r.rc {
                0 => {}
                49 => return Err(ErroAd::Credenciais),
                rc => return Err(ErroAd::Indisponivel(format!("bind respondeu {rc}"))),
            }
            (pessoa.grupos, pessoa.grupos_guid) = self.grupos(&mut ldap, &dn).await?;
            Ok(pessoa)
        })
    }

    fn conferir<'a>(&'a self, guids: &'a [String]) -> Futuro<'a, Result<Conferidas, ErroAd>> {
        Box::pin(async move {
            let mut ldap = self.conectar_servico().await?;
            let mut saida = Vec::with_capacity(guids.len());
            for guid in guids {
                saida.push(self.conferida(&mut ldap, guid).await);
            }
            Ok(saida)
        })
    }

    fn grupo<'a>(&'a self, nome: &'a str) -> Futuro<'a, Result<Option<GrupoAd>, ErroAd>> {
        Box::pin(async move {
            let mut ldap = self.conectar_servico().await?;
            let filtro = format!(
                "(&(objectClass=group)(sAMAccountName={}))",
                ldap_escape(nome)
            );
            let mut achados = self.procurar(&mut ldap, &filtro, &["objectGUID"]).await?;
            let Some(mut e) = achados.pop().filter(|_| achados.is_empty()) else {
                return Ok(None);
            };
            Ok(guid_de(&mut e).map(|guid| GrupoAd { guid, local: e.dn }))
        })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn guid_vai_e_volta_na_ordem_do_ad() {
        let bytes: Vec<u8> = (0..16).collect();
        let texto = guid_texto(&bytes).unwrap();
        assert_eq!(texto, "03020100-0504-0706-0809-0a0b0c0d0e0f");
        assert_eq!(
            guid_filtro(&texto).unwrap(),
            bytes
                .iter()
                .map(|b| format!("\\{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(guid_filtro("*)(objectClass=*"), None);
    }

    #[test]
    fn recusa_ldap_sem_tls_e_ca_invalida() {
        let novo = |url: &str, ca: &str| {
            ActiveDirectory::novo(url.into(), "b".into(), "c".into(), "s".into(), ca)
        };
        assert!(novo("ldap://ad.exemplo", "").is_err());
        assert!(novo("ldaps://ad.exemplo", "não é PEM").is_err());
    }
}
