FROM node:24.24.0-trixie-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1.101.0-slim-trixie AS rust
WORKDIR /src
# Camada de dependências: compila com fontes vazias para o cache sobreviver a mudanças no código.
COPY Cargo.toml Cargo.lock ./
COPY crates/api/Cargo.toml crates/api/
COPY crates/core/Cargo.toml crates/core/
COPY crates/vault/Cargo.toml crates/vault/
RUN mkdir -p crates/api/src crates/core/src crates/vault/src \
    && echo 'fn main() {}' > crates/api/src/main.rs \
    && touch crates/core/src/lib.rs crates/vault/src/lib.rs \
    && cargo build --release --locked
COPY crates/ crates/
COPY migrations/ migrations/
RUN touch crates/*/src/*.rs && cargo build --release --locked

FROM debian:13.6-slim
COPY --from=rust /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
COPY --from=rust /src/target/release/lastro /usr/local/bin/
COPY --from=web /web/dist /app/web
COPY LICENSE /usr/share/doc/lastro/
ENV ESTATICOS=/app/web
USER 10001:10001
ENTRYPOINT ["lastro"]
CMD ["servir"]
