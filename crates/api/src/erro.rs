//! Erros da API. Nenhum devolve detalhe interno nem o que o usuário digitou.

use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Query, Request},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

#[derive(Debug)]
pub enum Erro {
    NaoAutenticado,
    Proibido,
    NaoEncontrado,
    /// 409 com a versão atual do documento.
    Conflito(Value),
    PedidoInvalido,
    /// 422 com o que corrigir.
    Invalido(&'static str),
    /// 422: o campo parece conter uma senha cadastrada.
    PareceSenha(&'static str),
    /// 422: o campo contém uma chave ou token de formato conhecido.
    PareceChave(&'static str),
    ConfirmarSenha,
    /// 422 num campo de formulário: nome do campo e mensagem.
    Campo(&'static str, &'static str),
    /// 422: canal aberto, a pessoa precisa dizer quem vê a senha.
    EscolherGrupo,
    MuitasTentativas,
    /// 429: o limite da identidade ou do token.
    Limite,
    /// 409: a IA ia criar um grupo ou canal de nome parecido com os que já existem.
    Parecidos(Value),
    /// 409: `guardar` ia criar uma nota de título parecido com o de outras.
    Candidatas(Vec<Value>),
    /// 409: mudança que abre ou fecha acesso; devolve quem ganha, quem perde e o código a repetir.
    Previa(Value),
    Indisponivel(&'static str),
    Interno(String),
    /// Deadlock ou falha de serialização: o banco desfez tudo; o pedido roda mais uma vez.
    Disputa(String),
}

/// Marca na resposta que o pedido pode ser repetido.
#[derive(Clone)]
pub struct Repetir;

impl IntoResponse for Erro {
    fn into_response(self) -> Response {
        let (status, mensagem) = match &self {
            Erro::NaoAutenticado => (StatusCode::UNAUTHORIZED, "não autenticado"),
            Erro::Proibido => (StatusCode::FORBIDDEN, "proibido"),
            Erro::NaoEncontrado => (StatusCode::NOT_FOUND, "não encontrado"),
            Erro::Conflito(atual) => {
                let corpo = json!({ "erro": "o documento mudou", "atual": atual });
                return (StatusCode::CONFLICT, Json(corpo)).into_response();
            }
            Erro::Previa(efeito) => {
                let corpo = json!({ "erro": "confirme quem ganha e quem perde", "previa": efeito });
                return (StatusCode::CONFLICT, Json(corpo)).into_response();
            }
            Erro::Parecidos(lista) => {
                let corpo = json!({ "erro": "há nomes parecidos; use um deles ou mande mesmo_assim",
                                    "parecidos": lista });
                return (StatusCode::CONFLICT, Json(corpo)).into_response();
            }
            Erro::Candidatas(lista) => {
                let corpo = json!({ "erro": "há notas de título parecido; use substitui ou mande nova",
                                    "candidatas": lista });
                return (StatusCode::CONFLICT, Json(corpo)).into_response();
            }
            Erro::Limite => (StatusCode::TOO_MANY_REQUESTS, "limite atingido"),
            Erro::PedidoInvalido => (StatusCode::BAD_REQUEST, "pedido inválido"),
            Erro::Invalido(m) => (StatusCode::UNPROCESSABLE_ENTITY, *m),
            Erro::Campo(campo, m) => {
                let corpo = json!({ "erro": m, "campo": campo });
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(corpo)).into_response();
            }
            Erro::PareceSenha(campo) => {
                let corpo = json!({ "erro": "parece conter senha", "campo": campo });
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(corpo)).into_response();
            }
            Erro::PareceChave(campo) => {
                let corpo = json!({ "erro": "parece conter uma chave ou token de acesso; tire do texto, o lugar dela é o cofre",
                                    "campo": campo, "motivo": "chave" });
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(corpo)).into_response();
            }
            Erro::EscolherGrupo => {
                let corpo =
                    json!({ "erro": "escolha quem pode ver a senha", "campo": "grupo_segredo" });
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(corpo)).into_response();
            }
            Erro::ConfirmarSenha => (StatusCode::PRECONDITION_REQUIRED, "confirme sua senha"),
            Erro::MuitasTentativas => (StatusCode::TOO_MANY_REQUESTS, "muitas tentativas, aguarde"),
            Erro::Indisponivel(m) => (StatusCode::SERVICE_UNAVAILABLE, *m),
            Erro::Disputa(detalhe) => {
                eprintln!("disputa no banco: {detalhe}");
                let corpo = Json(json!({ "erro": "erro interno" }));
                let mut r = (StatusCode::INTERNAL_SERVER_ERROR, corpo).into_response();
                r.extensions_mut().insert(Repetir);
                return r;
            }
            Erro::Interno(detalhe) => {
                eprintln!("erro interno: {detalhe}");
                (StatusCode::INTERNAL_SERVER_ERROR, "erro interno")
            }
        };
        (status, Json(json!({ "erro": mensagem }))).into_response()
    }
}

/// SQLSTATE de um erro do banco.
pub fn codigo(e: &sqlx::Error) -> Option<String> {
    e.as_database_error()?.code().map(|c| c.into_owned())
}

impl From<sqlx::Error> for Erro {
    fn from(e: sqlx::Error) -> Self {
        match codigo(&e).as_deref() {
            Some("DT403") => Erro::Proibido,
            Some("DT404") => Erro::NaoEncontrado,
            // `statement_timeout`.
            Some("57014") => Erro::Indisponivel("o banco demorou demais"),
            Some("40001" | "40P01") => Erro::Disputa(e.to_string()),
            _ => Erro::Interno(e.to_string()),
        }
    }
}

impl From<lastro_vault::Erro> for Erro {
    fn from(e: lastro_vault::Erro) -> Self {
        eprintln!("{}", e.0);
        Erro::Indisponivel("cofre indisponível")
    }
}

/// `Json` que não devolve o texto do erro de leitura, que pode repetir o corpo.
pub struct Corpo<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Corpo<T> {
    type Rejection = Erro;

    async fn from_request(pedido: Request, estado: &S) -> Result<Self, Erro> {
        match Json::<T>::from_request(pedido, estado).await {
            Ok(Json(v)) => Ok(Corpo(v)),
            Err(_) => Err(Erro::PedidoInvalido),
        }
    }
}

/// `Query` com a mesma regra de `Corpo`.
pub struct Consulta<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for Consulta<T> {
    type Rejection = Erro;

    async fn from_request_parts(partes: &mut Parts, estado: &S) -> Result<Self, Erro> {
        match Query::<T>::from_request_parts(partes, estado).await {
            Ok(Query(v)) => Ok(Consulta(v)),
            Err(_) => Err(Erro::PedidoInvalido),
        }
    }
}
