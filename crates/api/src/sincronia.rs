//! Espelha no banco o estado das contas do AD. Na dúvida, não desativa.

use crate::{
    estado::Estado,
    fila,
    ldap::Pessoa,
    sessao::{atualizar_grupos, contem, derrubar},
};

/// Desativa quem o AD desabilitou ou apagou, reativa quem voltou e atualiza nome, login e grupos.
/// Qualquer erro na consulta abandona a rodada sem mudar ninguém.
pub async fn sincronizar(estado: &Estado) -> Result<(), String> {
    let Some(diretorio) = &estado.cfg.diretorio else {
        return Ok(());
    };
    let pool = &estado.cfg.pool;
    let banco = |e: sqlx::Error| e.to_string();
    let usuarios: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, guid_ad::text FROM usuarios WHERE tipo = 'pessoa'")
            .fetch_all(pool)
            .await
            .map_err(banco)?;
    if usuarios.is_empty() {
        return Ok(());
    }
    let guids: Vec<String> = usuarios.iter().map(|u| u.1.clone()).collect();
    let respostas = diretorio
        .conferir(&guids)
        .await
        .map_err(|e| format!("{e:?}"))?;
    if respostas.len() != usuarios.len() {
        return Err("o AD respondeu uma lista incompleta".into());
    }
    // Base de busca errada responde "não existe" para todos, sem erro.
    if usuarios.len() > 1 && respostas.iter().all(|r| matches!(r, Ok(None))) {
        return Err("nenhuma conta encontrada no AD: confira LDAP_BASE".into());
    }
    let motivo = "sincronia com o AD";
    // Quem não pôde ser conferido fica como está, sem renovar a validade do que veio do AD.
    let conferidas: Vec<(i64, Option<&Pessoa>)> = usuarios
        .iter()
        .zip(&respostas)
        .filter_map(|((id, _), r)| match r {
            Ok(p) => Some((*id, p.as_ref())),
            Err(e) => {
                eprintln!("usuário {id} não conferido: {e:?}");
                None
            }
        })
        .collect();
    // Primeiro as saídas, que liberam logins para quem os reaproveitou.
    for (id, _) in conferidas
        .iter()
        .filter(|(_, p)| p.is_none_or(|p| !p.ativo))
    {
        if let Err(e) = fila::definir_ativo(pool, *id, false, motivo).await {
            eprintln!("usuário {id} não desativado: {e}");
            continue;
        }
        derrubar(estado, *id);
    }
    for (id, pessoa) in &conferidas {
        let Some(p) = pessoa.filter(|p| p.ativo) else {
            continue;
        };
        let perdeu_acesso = !contem(&p.grupos, &estado.cfg.grupo_acesso);
        if perdeu_acesso {
            derrubar(estado, *id);
        }
        if let Err(e) = atualizar(pool, *id, p, perdeu_acesso, motivo).await {
            eprintln!("usuário {id} não atualizado: {e}");
            continue;
        }
        atualizar_grupos(estado, *id, &p.grupos);
    }
    Ok(())
}

async fn atualizar(
    pool: &sqlx::PgPool,
    id: i64,
    p: &Pessoa,
    perdeu_acesso: bool,
    motivo: &str,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    fila::exclusiva(&mut tx).await?;
    if perdeu_acesso {
        sqlx::query(
            "UPDATE tokens SET revogado_em = now() WHERE usuario_id = $1 AND revogado_em IS NULL",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "UPDATE usuarios SET login = $2, nome = $3, grupos_ad = $4::uuid[], conferido_em = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(&p.login)
    .bind(&p.nome)
    .bind(&p.grupos_guid)
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT definir_usuario_ativo($1, true, $2)")
        .bind(id)
        .bind(motivo)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}
