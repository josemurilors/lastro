//! Espelha no banco o estado das contas do AD. Na dúvida, não desativa.

use crate::{
    estado::Estado,
    sessao::{atualizar_grupos, derrubar},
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
    if usuarios.len() > 1 && respostas.iter().all(Option::is_none) {
        return Err("nenhuma conta encontrada no AD: confira LDAP_BASE".into());
    }
    let definir = "SELECT definir_usuario_ativo($1, $2, 'sincronia com o AD')";
    // Primeiro as saídas, que liberam logins para quem os reaproveitou.
    for ((id, _), _) in usuarios
        .iter()
        .zip(&respostas)
        .filter(|(_, p)| p.as_ref().is_none_or(|p| !p.ativo))
    {
        sqlx::query(definir)
            .bind(id)
            .bind(false)
            .execute(pool)
            .await
            .map_err(banco)?;
        derrubar(estado, *id);
    }
    for ((id, _), pessoa) in usuarios.iter().zip(&respostas) {
        let Some(p) = pessoa.as_ref().filter(|p| p.ativo) else {
            continue;
        };
        let atualizar = sqlx::query(
            "UPDATE usuarios SET login = $2, nome = $3, administrador = $4 WHERE id = $1",
        )
        .bind(id)
        .bind(&p.login)
        .bind(&p.nome)
        .bind(crate::sessao::contem(&p.grupos, &estado.cfg.grupo_admin))
        .execute(pool)
        .await;
        let reativar = sqlx::query(definir).bind(id).bind(true).execute(pool).await;
        // Uma conta com problema não impede as outras.
        if let Err(e) = atualizar.and(reativar) {
            eprintln!("usuário {id} não atualizado: {e}");
        }
        atualizar_grupos(estado, *id, &p.grupos);
    }
    Ok(())
}
