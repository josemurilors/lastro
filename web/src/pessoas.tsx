import { api, type Autor } from './api'
import { nome, quando, Situacao, useDados } from './comum'

type Pessoa = Autor & { id: number; administrador?: boolean; desativado_em: string | null; segredos_revelados?: { id: string; rotulo: string }[] }

export function Pessoas() {
  const { dados, erro, recarregar } = useDados(() => api<{ itens: Pessoa[] }>('GET', '/usuarios'), '')
  return (
    <>
      <h1>Pessoas</h1>
      {!dados ? (
        <Situacao dados={dados} erro={erro} repetir={recarregar} />
      ) : (
        <div className="rolagem">
          <table className="tabela">
            <thead>
              <tr><th>Nome</th><th>Usuário</th><th>Situação</th></tr>
            </thead>
            <tbody>
              {dados.itens.map((p) => (
                <tr key={p.id}>
                  <td>
                    {nome(p)}
                    {p.administrador && <div className="discreto">administrador</div>}
                  </td>
                  <td className="mono">{p.login}</td>
                  <td>
                    {p.ativo ? 'ativa' : `desativada em ${p.desativado_em ? quando(p.desativado_em) : '?'}`}
                    {!!p.segredos_revelados?.length && (
                      <div>Trocar, porque viu: {p.segredos_revelados.map((s) => s.rotulo).join(', ')}</div>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  )
}
