//! `lastro executor`: único processo que lê `maquinas/` e conecta nos servidores
//! (docs/acesso-a-servidores.md). As regras de quem pode executar o quê ficam no banco (0017).

use std::{
    fs::{DirBuilder, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use lastro_core::{chaves, sanitizador};
use lastro_vault::Cofre;
use serde::Deserialize;
use sqlx::{Connection, PgConnection, types::Json};

use crate::{Falha, banco, identidade::Modo, segredo, variavel};

const PRAZO: Duration = Duration::from_secs(60);
/// Por saída (padrão e de erro).
const LIMITE: usize = 64 * 1024;
/// Maior senha. Lê isso além do limite e filtra antes de cortar, para o corte não deixar meia
/// senha passar.
const MARGEM: usize = 10_000;
const LEITURA: usize = LIMITE + MARGEM;

#[derive(Deserialize)]
struct Pedido {
    id: i64,
    comando: String,
    endereco: String,
    porta: u16,
    usuario: String,
    chave_host: String,
    credencial: String,
}

struct Resultado {
    estado: &'static str,
    codigo: Option<i32>,
    saida: Option<String>,
    erro: Option<String>,
    cortado: bool,
    falha: Option<String>,
    /// Bytes que chegaram na saída e no erro, guardados ou não.
    total: [usize; 2],
}

impl Resultado {
    fn falhou(motivo: impl Into<String>) -> Self {
        Resultado {
            estado: "falhou",
            codigo: None,
            saida: None,
            erro: None,
            cortado: false,
            falha: Some(motivo.into()),
            total: [0; 2],
        }
    }
}

struct Executor {
    id: String,
    cofre: Cofre,
    chave_hmac: Vec<u8>,
}

pub async fn executar() -> Result<(), Falha> {
    let (modo, _) = Modo::ler(&variavel("AUTH_MODE"), !variavel("LDAP_URL").is_empty())?;
    if modo == Modo::Aberto {
        return Err("o acesso a servidores fica desligado com AUTH_MODE=none".into());
    }
    let chave_hmac = segredo("chave_hmac").into_bytes();
    if chave_hmac.len() < 32 {
        return Err("chave_hmac ausente ou curta".into());
    }
    let pasta = PathBuf::from(std::env::var("SEGREDOS").unwrap_or_else(|_| "/run/secrets".into()));
    let bao = std::env::var("BAO_ADDR").unwrap_or_else(|_| "http://openbao:8200".into());
    let mut sorteio = [0u8; 4];
    getrandom::fill(&mut sorteio)?;
    let executor = Executor {
        id: format!(
            "{}-{:08x}",
            variavel("HOSTNAME"),
            u32::from_le_bytes(sorteio)
        ),
        cofre: Cofre::novo(
            bao,
            pasta.join("executor_role_id"),
            pasta.join("executor_secret_id"),
        )
        .no_mount("maquinas"),
        chave_hmac,
    };
    let opcoes = banco("lastro_executor", "senha_executor")?;
    eprintln!("executor {} esperando pedidos aprovados", executor.id);
    loop {
        let falha = match PgConnection::connect_with(&opcoes).await {
            Ok(mut conexao) => executor.atender(&mut conexao).await.err(),
            Err(e) => Some(e),
        };
        if let Some(e) = falha {
            eprintln!("banco indisponível: {e}");
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

impl Executor {
    // shortcut: um comando por vez em cada processo; com muitos servidores, suba mais réplicas
    // (`--scale executor=N`) ou execute em tarefas com uma conexão para cada.
    async fn atender(&self, conexao: &mut PgConnection) -> Result<(), sqlx::Error> {
        loop {
            sqlx::query("SELECT acesso_abandonados()")
                .execute(&mut *conexao)
                .await?;
            sqlx::query("SELECT acesso_limpar()")
                .execute(&mut *conexao)
                .await?;
            let pedido: Option<Json<Pedido>> = sqlx::query_scalar("SELECT acesso_reservar($1)")
                .bind(&self.id)
                .fetch_one(&mut *conexao)
                .await?;
            let Some(Json(pedido)) = pedido else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            let r = self.rodar(conexao, &pedido).await;
            eprintln!("pedido {}: {}", pedido.id, r.estado);
            sqlx::query("SELECT acesso_concluir($1, $2, $3, $4, $5, $6, $7, $8)")
                .bind(pedido.id)
                .bind(&self.id)
                .bind(r.estado)
                .bind(r.codigo)
                .bind(r.saida)
                .bind(r.erro)
                .bind(r.cortado)
                .bind(r.falha)
                .execute(&mut *conexao)
                .await?;
        }
    }

    /// Senha cadastrada ou chave de formato conhecido no texto, pelo mesmo filtro da API.
    async fn tem_segredo(
        &self,
        conexao: &mut PgConnection,
        texto: &str,
    ) -> Result<bool, sqlx::Error> {
        if chaves::achar(texto).is_some() {
            return Ok(true);
        }
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM segredos WHERE impressoes && $1)")
            .bind(sanitizador::candidatas(&self.chave_hmac, texto))
            .fetch_one(conexao)
            .await
    }

    async fn rodar(&self, conexao: &mut PgConnection, p: &Pedido) -> Resultado {
        match self.tem_segredo(conexao, &variantes(&p.comando)).await {
            Ok(false) => {}
            Ok(true) => return Resultado::falhou("recusado: o comando tem uma senha ou chave"),
            Err(_) => return Resultado::falhou("o filtro de senhas falhou; nada foi executado"),
        }
        let chave = match self.cofre.ler(&p.credencial).await {
            Ok(c) => c,
            Err(e) => return Resultado::falhou(e.0),
        };
        let pasta = std::env::temp_dir().join(format!("acesso-{}", p.id));
        let mut r = match ssh(p, &chave, &pasta) {
            Ok(r) => r,
            Err(e) => return Resultado::falhou(format!("não consegui rodar o ssh: {e}")),
        };
        let texto = [&r.saida, &r.erro]
            .map(|t| variantes(t.as_deref().unwrap_or_default()))
            .join("\n");
        let retida = match self.tem_segredo(conexao, &texto).await {
            Ok(false) => None,
            Ok(true) => Some("saída retida: tinha uma senha ou chave"),
            Err(_) => Some("saída retida: o filtro de senhas falhou"),
        };
        if let Some(motivo) = retida {
            (r.saida, r.erro) = (None, None);
            r.falha = Some(motivo.into());
        }
        for (texto, total) in [&mut r.saida, &mut r.erro].into_iter().zip(r.total) {
            if let Some(texto) = texto {
                *texto = limpar(texto, "");
                // A leitura parou no meio: o fim pode ser o começo de uma senha, e tirar os
                // controles o traz para dentro do limite.
                let limite = if total > LEITURA {
                    texto.len().saturating_sub(MARGEM).min(LIMITE)
                } else {
                    LIMITE
                };
                r.cortado |= cortar(texto, limite);
            }
        }
        r
    }
}

/// Sem sequências de terminal nem controles, menos `\n` e `\t`. `no_lugar` entra onde algo saiu; o
/// que quebrava a linha continua quebrando.
fn limpar(texto: &str, no_lugar: &str) -> String {
    let mut saida = String::with_capacity(texto.len());
    let mut c = texto.chars().peekable();
    while let Some(x) = c.next() {
        let inicio = match x {
            '\x1b' => c.next_if(|y| (' '..='~').contains(y)),
            // Os mesmos inícios em um caractere só (C1).
            '\u{9b}' => Some('['),
            '\u{9d}' => Some(']'),
            '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => Some('P'),
            '\r' => {
                if c.peek() != Some(&'\n') {
                    saida.push('\n');
                }
                continue;
            }
            '\x0b' | '\x0c' | '\u{85}' => {
                saida.push('\n');
                continue;
            }
            '\n' | '\t' => {
                saida.push(x);
                continue;
            }
            x if x.is_control() => None,
            x => {
                saida.push(x);
                continue;
            }
        };
        let mut quebra = false;
        match inicio {
            // CSI: parâmetros e um final; alguns finais levam o cursor a outra linha.
            Some('[') => {
                while c.next_if(|y| (' '..='?').contains(y)).is_some() {}
                quebra = c
                    .next_if(|y| ('@'..='~').contains(y))
                    .is_some_and(|y| "ABEFHfd".contains(y));
            }
            // OSC, DCS e afins: texto até BEL ou ST, sem passar do fim da linha.
            Some(']' | 'P' | 'X' | '^' | '_') => {
                while let Some(y) = c.next_if(|&y| y != '\n' && y != '\r') {
                    if matches!(y, '\x07' | '\u{9c}')
                        || y == '\x1b' && c.next_if_eq(&'\\').is_some()
                    {
                        break;
                    }
                }
            }
            Some(' '..='/') => {
                while c.next_if(|y| (' '..='/').contains(y)).is_some() {}
                c.next_if(|y| ('0'..='~').contains(y));
            }
            Some(y) => quebra = matches!(y, 'D' | 'E' | 'M'),
            None => {}
        }
        saida.push_str(if quebra { "\n" } else { no_lugar });
    }
    saida
}

/// O texto como o filtro precisa olhar: como será gravado; com um espaço onde saiu uma sequência,
/// para a senha colada a ela; e só sem os caracteres soltos (controle ou UTF-8 inválido), para a
/// senha partida por um deles.
fn variantes(texto: &str) -> String {
    let colado = texto
        .chars()
        .filter(|&c| matches!(c, '\n' | '\t') || !c.is_control() && c != '\u{fffd}')
        .collect();
    let mut v = vec![limpar(texto, ""), limpar(texto, " "), colado];
    v.dedup();
    v.join("\n")
}

/// `true` se encurtou.
fn cortar(texto: &mut String, limite: usize) -> bool {
    let mut fim = texto.len().min(limite);
    while !texto.is_char_boundary(fim) {
        fim -= 1;
    }
    let encurtou = fim < texto.len();
    texto.truncate(fim);
    encurtou
}

/// A chave em disco só enquanto o ssh roda (`/tmp` é tmpfs): sai em qualquer caminho.
struct Temporario<'a>(&'a Path);

impl Drop for Temporario<'_> {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(self.0) {
            eprintln!("não consegui apagar {}: {e}", self.0.display());
        }
    }
}

fn gravar(arquivo: &Path, conteudo: &str) -> std::io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(arquivo)?;
    f.write_all(conteudo.as_bytes())?;
    // O OpenSSH recusa chave sem fim de linha.
    if !conteudo.ends_with('\n') {
        f.write_all(b"\n")?;
    }
    Ok(())
}

/// Nada da configuração do usuário ou da máquina, sem agente, túnel, pty ou senha.
fn argumentos(p: &Pedido, pasta: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["-F", "/dev/null", "-T"].map(String::from).into();
    let opcoes = [
        "StrictHostKeyChecking=yes".into(),
        format!("UserKnownHostsFile={}", pasta.join("hosts").display()),
        "GlobalKnownHostsFile=/dev/null".into(),
        // A linha do known_hosts não depende de como o endereço e a porta foram escritos.
        "HostKeyAlias=lastro-destino".into(),
        "UpdateHostKeys=no".into(),
        "BatchMode=yes".into(),
        "IdentitiesOnly=yes".into(),
        "IdentityAgent=none".into(),
        "PreferredAuthentications=publickey".into(),
        "PasswordAuthentication=no".into(),
        "KbdInteractiveAuthentication=no".into(),
        "ForwardAgent=no".into(),
        "ForwardX11=no".into(),
        "ClearAllForwardings=yes".into(),
        "Tunnel=no".into(),
        "PermitLocalCommand=no".into(),
        "ProxyCommand=none".into(),
        "ConnectTimeout=10".into(),
        // O registro vai para um arquivo (-E), separado do erro do comando.
        "LogLevel=DEBUG1".into(),
    ];
    for o in opcoes {
        a.extend(["-o".into(), o]);
    }
    a.extend([
        "-E".into(),
        pasta.join("registro").display().to_string(),
        "-i".into(),
        pasta.join("chave").display().to_string(),
        "-p".into(),
        p.porta.to_string(),
        "-l".into(),
        p.usuario.clone(),
        p.endereco.clone(),
        // Depois disto nada é opção: o comando vai inteiro para o shell do servidor.
        "--".into(),
        p.comando.clone(),
    ]);
    a
}

/// Guarda até `LEITURA` bytes e descarta o resto, para o comando não travar no cano cheio.
fn ler(mut de: impl Read + Send + 'static) -> std::thread::JoinHandle<(String, usize)> {
    std::thread::spawn(move || {
        let (mut guardado, mut total) = (Vec::new(), 0usize);
        let mut bloco = [0u8; 8192];
        while let Ok(n @ 1..) = de.read(&mut bloco) {
            total += n;
            let cabe = n.min(LEITURA - guardado.len());
            guardado.extend_from_slice(&bloco[..cabe]);
        }
        (String::from_utf8_lossy(&guardado).into_owned(), total)
    })
}

/// O que o registro do ssh prova: se o comando foi enviado e, se não, os motivos.
fn registro(arquivo: &Path) -> (bool, String) {
    let Ok(f) = File::open(arquivo) else {
        return (true, String::new()); // sem registro não há prova
    };
    let (mut enviado, mut motivos) = (false, String::new());
    for linha in BufReader::new(f).split(b'\n') {
        let Ok(linha) = linha else {
            return (true, motivos);
        };
        let linha = String::from_utf8_lossy(&linha);
        enviado |= linha.starts_with("debug1: Sending command:");
        if !linha.starts_with("debug") && motivos.len() < LIMITE {
            motivos.push_str(&linha);
            motivos.push('\n');
        }
    }
    (enviado, motivos)
}

// Bloqueia a thread principal de propósito: o processo só atende um pedido por vez.
fn ssh(p: &Pedido, chave: &str, pasta: &Path) -> std::io::Result<Resultado> {
    DirBuilder::new().mode(0o700).create(pasta)?;
    let _apagar = Temporario(pasta);
    gravar(&pasta.join("chave"), chave)?;
    gravar(
        &pasta.join("hosts"),
        &format!("lastro-destino {}", p.chave_host),
    )?;
    let mut filho = Command::new("/usr/bin/ssh")
        .args(argumentos(p, pasta))
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let saida = ler(filho.stdout.take().expect("stdout em cano"));
    let erro = ler(filho.stderr.take().expect("stderr em cano"));
    let fim = Instant::now() + PRAZO;
    let status = loop {
        if let Some(status) = filho.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= fim {
            filho.kill()?;
            filho.wait()?;
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (saida, total_saida) = saida.join().unwrap_or_default();
    let (mut erro, mut total_erro) = erro.join().unwrap_or_default();
    let codigo = status.and_then(|s| s.code());
    let (enviado, motivos) = registro(&pasta.join("registro"));
    if !enviado {
        (total_erro, erro) = (motivos.len(), motivos);
    }
    let (estado, falha) = match codigo {
        None => (
            "desconhecido",
            Some("passou de 60 s; o comando pode continuar no servidor"),
        ),
        Some(255) if !enviado => ("falhou", Some("o ssh não conectou; o comando não rodou")),
        // A conexão pode ter caído com o comando rodando.
        Some(255) => (
            "desconhecido",
            Some("a conexão caiu, ou o comando saiu com 255; ele pode ter rodado"),
        ),
        Some(_) => ("concluido", None),
    };
    Ok(Resultado {
        estado,
        codigo,
        saida: Some(saida),
        erro: Some(erro),
        cortado: total_saida > LIMITE || total_erro > LIMITE,
        falha: falha.map(String::from),
        total: [total_saida, total_erro],
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn comando_nao_vira_opcao_e_corte_respeita_o_caractere() {
        let p = Pedido {
            id: 1,
            comando: "-oProxyCommand=sh".into(),
            endereco: "servidor".into(),
            porta: 22,
            usuario: "claude".into(),
            chave_host: String::new(),
            credencial: String::new(),
        };
        let a = argumentos(&p, Path::new("/tmp/x"));
        assert_eq!(a[a.len() - 3..], ["servidor", "--", "-oProxyCommand=sh"]);
        let mut t = "aé".to_string();
        assert!(cortar(&mut t, 2));
        assert_eq!(t, "a");
        assert!(!cortar(&mut t, 2));
    }

    #[test]
    fn controles_saem_sem_emendar_linhas() {
        let t = "a\x1b[31;1mverde\x1b[0m\r\nb\rc\x1b]0;titulo\x07d\x1b(Be\0f\x1b[2;1Hg\u{9b}1mh\ti";
        assert_eq!(limpar(t, ""), "averde\nb\ncdef\ngh\ti");
        for partida in [
            "se\x1bnha",
            "se\0nha",
            "se\u{fffd}nha",
            "se\rnha",
            "se\x1b[1mnha",
        ] {
            assert!(
                variantes(partida).split('\n').any(|l| l == "senha"),
                "{partida:?}"
            );
        }
        assert!(variantes("x\x1b[1msenha").contains("x senha"));
    }
}
