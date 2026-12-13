//! Respostas guardadas das sessões do Modo Cliente.
//!
//! Uma queda da conexão pode acontecer com pedidos no caminho: o computador não sabe se o
//! servidor recebeu, se ainda está executando ou se a resposta se perdeu. Repetir às cegas pode
//! emitir a mesma NFS-e duas vezes. Por isso cada pedido de uma sessão fica anotado desde a
//! chegada e a resposta fica guardada até o computador mostrar que a recebeu (o pong de um ping
//! enviado depois dela) ou até a sessão vencer. Ao reconectar, ele pergunta pelos pedidos que
//! ficaram sem resposta (`resultados`) e recebe a resposta, "em andamento" ou "não recebido"
//! (este pode ser repetido: o servidor nunca o executou).
use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};

/// Resposta maior que isso não é guardada: o computador recebe "sem resposta guardada".
const LIMITE_RESPOSTA: usize = 256 * 1024;
/// Soma das respostas guardadas de todas as sessões; acima disso saem as mais antigas.
const LIMITE_TOTAL: usize = 64 * 1024 * 1024;
const LIMITE_POR_SESSAO: usize = 256;
/// Quanto uma resposta fica guardada além da tolerância a quedas (operações longas, como a
/// emissão, terminam depois da queda).
const SOBRA: Duration = Duration::from_secs(5 * 60);
/// Um pedido "em andamento" sem fim (não deveria acontecer) sai depois disso. O Modo Cliente
/// espera sem prazo enquanto o servidor diz "em andamento" (um pacote de vários GB pode levar
/// mais de uma hora): este limite só limpa o que ficou para trás.
const LIMITE_ANDAMENTO: Duration = Duration::from_secs(24 * 60 * 60);

enum Situacao {
    Andamento,
    Pronta {
        /// `None`: a resposta não coube no limite ou saiu para dar lugar a outras.
        resposta: Option<Value>,
        bytes: usize,
        /// Conexão e número do último ping enviado antes da resposta.
        enviada: Option<(u32, u32)>,
    },
}

struct Pedido {
    id: u32,
    /// Chegada (em andamento) ou fim da execução (pronta).
    desde: Instant,
    situacao: Situacao,
}

#[derive(Default)]
struct Guarda {
    sessoes: HashMap<u32, VecDeque<Pedido>>,
    bytes: usize,
}

impl Guarda {
    fn limpar(&mut self, agora: Instant, validade: Duration) {
        let mut liberados = 0;
        self.sessoes.retain(|_, pedidos| {
            pedidos.retain(|p| {
                let fica = match &p.situacao {
                    Situacao::Andamento => agora.duration_since(p.desde) < LIMITE_ANDAMENTO,
                    Situacao::Pronta { .. } => agora.duration_since(p.desde) < validade,
                };
                if !fica && let Situacao::Pronta { bytes, .. } = &p.situacao {
                    liberados += bytes;
                }
                fica
            });
            !pedidos.is_empty()
        });
        self.bytes -= liberados;
    }

    /// Tira o corpo das respostas mais antigas até a soma caber no limite.
    fn caber(&mut self) {
        while self.bytes > LIMITE_TOTAL {
            let mais_antiga = self
                .sessoes
                .values_mut()
                .flat_map(|pedidos| pedidos.iter_mut())
                .filter(|p| matches!(&p.situacao, Situacao::Pronta { resposta: Some(_), .. }))
                .min_by_key(|p| p.desde);
            let Some(pedido) = mais_antiga else { break };
            if let Situacao::Pronta { resposta, bytes, .. } = &mut pedido.situacao {
                *resposta = None;
                self.bytes -= *bytes;
                *bytes = 0;
            }
        }
    }

    fn remover(&mut self, sessao: u32, indice: usize) -> Option<Pedido> {
        let pedidos = self.sessoes.get_mut(&sessao)?;
        let pedido = pedidos.remove(indice)?;
        if let Situacao::Pronta { bytes, .. } = &pedido.situacao {
            self.bytes -= bytes;
        }
        if pedidos.is_empty() {
            self.sessoes.remove(&sessao);
        }
        Some(pedido)
    }

    fn indice(&self, sessao: u32, id: u32) -> Option<usize> {
        self.sessoes.get(&sessao)?.iter().position(|p| p.id == id)
    }
}

#[derive(Default)]
pub(crate) struct Respostas(Mutex<Guarda>);

fn validade() -> Duration {
    crate::servidor_regras::tolerancia_queda() + SOBRA
}

impl Respostas {
    fn guarda(&self) -> std::sync::MutexGuard<'_, Guarda> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// O pedido chegou: a partir daqui ele nunca é "não recebido".
    pub(crate) fn recebido(&self, sessao: u32, id: u32) {
        let agora = Instant::now();
        let mut guarda = self.guarda();
        guarda.limpar(agora, validade());
        if let Some(i) = guarda.indice(sessao, id) {
            guarda.remover(sessao, i);
        }
        let pedidos = guarda.sessoes.entry(sessao).or_default();
        let mut liberados = 0;
        while pedidos.len() >= LIMITE_POR_SESSAO {
            match pedidos.iter().position(|p| matches!(p.situacao, Situacao::Pronta { .. })) {
                Some(i) => {
                    if let Some(Pedido { situacao: Situacao::Pronta { bytes, .. }, .. }) = pedidos.remove(i) {
                        liberados += bytes;
                    }
                }
                None => break,
            }
        }
        pedidos.push_back(Pedido { id, desde: agora, situacao: Situacao::Andamento });
        guarda.bytes -= liberados;
    }

    /// O pedido não chegou a executar (a sessão já estava em outra conexão): pode ser repetido.
    pub(crate) fn descartar(&self, sessao: u32, id: u32) {
        let mut guarda = self.guarda();
        if let Some(i) = guarda.indice(sessao, id)
            && guarda.sessoes[&sessao][i].situacao.andamento()
        {
            guarda.remover(sessao, i);
        }
    }

    /// A execução terminou: `resposta` é o envelope (`{"ok": ...}` ou `{"erro": ...}`).
    pub(crate) fn pronto(&self, sessao: u32, id: u32, resposta: &Value) {
        let texto = resposta.to_string();
        let guardada = (texto.len() <= LIMITE_RESPOSTA).then(|| resposta.clone());
        let bytes = guardada.as_ref().map_or(0, |_| texto.len());
        let mut guarda = self.guarda();
        let Some(i) = guarda.indice(sessao, id) else { return };
        let Some(pedido) = guarda.sessoes.get_mut(&sessao).and_then(|p| p.get_mut(i)) else { return };
        if !pedido.situacao.andamento() {
            return;
        }
        pedido.desde = Instant::now();
        pedido.situacao = Situacao::Pronta { resposta: guardada, bytes, enviada: None };
        guarda.bytes += bytes;
        guarda.caber();
    }

    /// A resposta saiu pela conexão `conexao` depois do ping número `batida`.
    pub(crate) fn enviado(&self, sessao: u32, id: u32, conexao: u32, batida: u32) {
        let mut guarda = self.guarda();
        let Some(i) = guarda.indice(sessao, id) else { return };
        if let Some(Pedido { situacao: Situacao::Pronta { enviada, .. }, .. }) =
            guarda.sessoes.get_mut(&sessao).and_then(|p| p.get_mut(i))
        {
            *enviada = Some((conexao, batida));
        }
    }

    /// Chegou o pong do ping número `batida` da conexão: tudo o que ela enviou antes desse ping
    /// já foi lido pelo computador (a conexão entrega na ordem).
    pub(crate) fn confirmar(&self, sessao: u32, conexao: u32, batida: u32) {
        let mut guarda = self.guarda();
        let Some(pedidos) = guarda.sessoes.get_mut(&sessao) else { return };
        let mut liberados = 0;
        pedidos.retain(|p| match &p.situacao {
            Situacao::Pronta { enviada: Some((c, b)), bytes, .. } if *c == conexao && *b < batida => {
                liberados += bytes;
                false
            }
            _ => true,
        });
        if pedidos.is_empty() {
            guarda.sessoes.remove(&sessao);
        }
        guarda.bytes -= liberados;
    }

    /// O que aconteceu com cada pedido. A resposta entregue aqui sai da guarda.
    pub(crate) fn buscar(&self, sessao: u32, ids: &[u32]) -> Value {
        let mut guarda = self.guarda();
        guarda.limpar(Instant::now(), validade());
        let mut saida = Map::new();
        for &id in ids {
            let situacao = match guarda.indice(sessao, id) {
                None => json!({"situacao": "nao_recebido"}),
                Some(i) if guarda.sessoes[&sessao][i].situacao.andamento() => {
                    json!({"situacao": "em_andamento"})
                }
                Some(i) => match guarda.remover(sessao, i).map(|p| p.situacao) {
                    Some(Situacao::Pronta { resposta: Some(resposta), .. }) => {
                        json!({"situacao": "pronta", "resposta": resposta})
                    }
                    _ => json!({"situacao": "sem_resposta"}),
                },
            };
            saida.insert(id.to_string(), situacao);
        }
        Value::Object(saida)
    }

    /// A sessão terminou (saiu ou venceu).
    pub(crate) fn esquecer(&self, sessao: u32) {
        let mut guarda = self.guarda();
        if let Some(pedidos) = guarda.sessoes.remove(&sessao) {
            let bytes: usize = pedidos
                .iter()
                .map(|p| match &p.situacao {
                    Situacao::Pronta { bytes, .. } => *bytes,
                    Situacao::Andamento => 0,
                })
                .sum();
            guarda.bytes -= bytes;
        }
    }

    #[cfg(test)]
    fn bytes(&self) -> usize {
        self.guarda().bytes
    }
}

impl Situacao {
    fn andamento(&self) -> bool {
        matches!(self, Self::Andamento)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn situacao(r: &Respostas, sessao: u32, id: u32) -> Value {
        r.buscar(sessao, &[id])[id.to_string()].clone()
    }

    #[test]
    fn pedido_atravessa_a_queda() {
        let r = Respostas::default();
        assert_eq!(situacao(&r, 1, 7)["situacao"], "nao_recebido");
        r.recebido(1, 7);
        assert_eq!(situacao(&r, 1, 7)["situacao"], "em_andamento");
        // Outra sessão não vê os pedidos desta.
        assert_eq!(situacao(&r, 2, 7)["situacao"], "nao_recebido");
        let resposta = json!({"ok": {"numero": 94}});
        r.pronto(1, 7, &resposta);
        r.enviado(1, 7, 10, 3);
        // O pong do mesmo ping (enviado antes da resposta) não confirma nada.
        r.confirmar(1, 10, 3);
        // O pong de outra conexão também não.
        r.confirmar(1, 11, 9);
        let lida = situacao(&r, 1, 7);
        assert_eq!(lida, json!({"situacao": "pronta", "resposta": resposta}));
        // Entregue uma vez, sai da guarda.
        assert_eq!(situacao(&r, 1, 7)["situacao"], "nao_recebido");
        assert_eq!(r.bytes(), 0);
    }

    #[test]
    fn pong_seguinte_confirma_a_entrega() {
        let r = Respostas::default();
        r.recebido(1, 1);
        r.recebido(1, 2);
        r.pronto(1, 1, &json!({"ok": 1}));
        r.pronto(1, 2, &json!({"ok": 2}));
        r.enviado(1, 1, 10, 4);
        r.confirmar(1, 10, 5);
        assert_eq!(situacao(&r, 1, 1)["situacao"], "nao_recebido");
        // A 2 ficou pronta sem sair pela conexão (a conexão caiu antes): continua guardada.
        assert_eq!(situacao(&r, 1, 2)["resposta"], json!({"ok": 2}));
    }

    #[test]
    fn descartado_pode_ser_repetido_e_pronto_nao_volta_atras() {
        let r = Respostas::default();
        r.recebido(1, 3);
        r.descartar(1, 3);
        assert_eq!(situacao(&r, 1, 3)["situacao"], "nao_recebido");
        r.recebido(1, 4);
        r.pronto(1, 4, &json!({"ok": null}));
        r.descartar(1, 4);
        r.pronto(1, 4, &json!({"erro": {"tipo": "X"}}));
        assert_eq!(situacao(&r, 1, 4)["resposta"], json!({"ok": null}));
    }

    #[test]
    fn resposta_grande_e_limites() {
        let r = Respostas::default();
        r.recebido(1, 1);
        r.pronto(1, 1, &json!({"ok": "x".repeat(LIMITE_RESPOSTA + 1)}));
        assert_eq!(r.bytes(), 0);
        assert_eq!(situacao(&r, 1, 1)["situacao"], "sem_resposta");
        for id in 0..(LIMITE_POR_SESSAO as u32 + 10) {
            r.recebido(5, id);
            r.pronto(5, id, &json!({"ok": id}));
        }
        // As mais antigas saíram para caber as novas; as últimas continuam.
        assert_eq!(situacao(&r, 5, 0)["situacao"], "nao_recebido");
        assert_eq!(situacao(&r, 5, LIMITE_POR_SESSAO as u32 + 9)["resposta"]["ok"], LIMITE_POR_SESSAO + 9);
        r.esquecer(5);
        assert_eq!(r.bytes(), 0);
    }

    #[test]
    fn soma_acima_do_limite_tira_as_mais_antigas() {
        let r = Respostas::default();
        let grande = json!({"ok": "y".repeat(LIMITE_RESPOSTA - 20)});
        let quantas = LIMITE_TOTAL / (LIMITE_RESPOSTA - 10) + 3;
        for id in 0..quantas as u32 {
            let sessao = id % 7;
            r.recebido(sessao, id);
            r.pronto(sessao, id, &grande);
        }
        assert!(r.bytes() <= LIMITE_TOTAL);
        assert_eq!(situacao(&r, 0, 0)["situacao"], "sem_resposta");
        let ultima = quantas as u32 - 1;
        assert_eq!(situacao(&r, ultima % 7, ultima)["situacao"], "pronta");
    }

    #[test]
    fn mesmo_numero_recebido_de_novo_recomeca() {
        let r = Respostas::default();
        r.recebido(1, 9);
        r.pronto(1, 9, &json!({"ok": "antiga"}));
        r.recebido(1, 9);
        assert_eq!(situacao(&r, 1, 9)["situacao"], "em_andamento");
        assert_eq!(r.bytes(), 0);
    }
}
