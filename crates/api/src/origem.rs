//! Quem pode abrir pedido na API: o próprio contêiner (healthcheck) e o proxy. Os serviços
//! `conversor` e `modelo` dividem uma rede com ela e leem arquivo de estranho: um deles
//! comprometido mandaria `Host` e `Origin` forjados. Vale o endereço da conexão, nunca cabeçalho.
//! Lista do que entra, e não do que fica de fora: nome que não resolve fecha a porta.

use std::net::{IpAddr, SocketAddr};

use axum::{
    extract::{ConnectInfo, Request},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};

/// O serviço do Compose que encaminha os pedidos.
const PROXY: &str = "caddy";

async fn aceita(proxy: &str, ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    ip.is_loopback()
        || tokio::net::lookup_host((proxy, 0))
            .await
            .is_ok_and(|mut achados| achados.any(|a| a.ip() == ip))
}

pub async fn so_do_proxy(
    ConnectInfo(de): ConnectInfo<SocketAddr>,
    pedido: Request,
    proximo: Next,
) -> Response {
    if !aceita(PROXY, de.ip()).await {
        return StatusCode::FORBIDDEN.into_response();
    }
    proximo.run(pedido).await
}

#[cfg(test)]
mod testes {
    use super::*;

    #[tokio::test]
    async fn so_o_proprio_contener_e_o_proxy() {
        let de_fora: IpAddr = "172.20.0.9".parse().unwrap();
        assert!(!aceita("nao-existe.invalid", de_fora).await);
        assert!(aceita("nao-existe.invalid", "127.0.0.1".parse().unwrap()).await);
        assert!(aceita("172.20.0.9", "::ffff:172.20.0.9".parse().unwrap()).await);
        assert!(!aceita("172.20.0.8", de_fora).await);
    }
}
