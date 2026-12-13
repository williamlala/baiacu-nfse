//! Presença e reservas de edição. A transação do cadastro ainda confere sua revisão.
use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use crate::{
    erro::{Erro, Res},
    usuarios::Usuario,
};

/// Quanto a sessão espera pelo computador depois de uma queda (regra do painel do servidor).
fn tolerancia() -> Duration {
    crate::servidor_regras::tolerancia_queda()
}

/// Sessão com a conexão aberta: o pong de cada ping (a cada 30 s) renova o prazo, com folga para
/// um ping atrasado mesmo quando a tolerância escolhida é curta.
const PRAZO_CONECTADA: Duration = Duration::from_secs(90);

fn prazo_conectada() -> Duration {
    tolerancia().max(PRAZO_CONECTADA)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Recurso {
    Prestador(String),
    Tomador(String, String),
}

impl Recurso {
    fn prestador(&self) -> &str {
        match self {
            Self::Prestador(p) | Self::Tomador(p, _) => p,
        }
    }

    fn conflita(&self, acesso: Acesso, outro: &Self, acesso_outro: Acesso) -> bool {
        if self == outro {
            return acesso == Acesso::Exclusivo || acesso_outro == Acesso::Exclusivo;
        }
        self.prestador() == outro.prestador()
            && ((matches!(self, Self::Prestador(_)) && acesso == Acesso::Exclusivo)
                || (matches!(outro, Self::Prestador(_)) && acesso_outro == Acesso::Exclusivo))
    }

    fn descricao(&self) -> String {
        match self {
            Self::Prestador(p) => format!("prestador {}", crate::texto::format_documento(p)),
            Self::Tomador(_, t) => format!("tomador {}", crate::texto::format_documento(t)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Acesso {
    Compartilhado,
    Exclusivo,
}

struct Reserva {
    acesso: Acesso,
    ficha: String,
}

struct Sessao {
    conexao: Option<u32>,
    dispositivo: String,
    operador: String,
    prestador: Option<String>,
    aberta: u64,
    contato: u64,
    prazo: Instant,
    tarefa: Option<&'static str>,
    reservas: BTreeMap<Recurso, Reserva>,
}

#[derive(Default)]
struct Situacao {
    sessoes: BTreeMap<u32, Sessao>,
    conflitos: u64,
}

#[derive(Default)]
pub(crate) struct Sessoes(Mutex<Situacao>);

fn segundos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn invalida() -> Erro {
    Erro::novo(
        "SessaoExpirada",
        "A sessão foi retomada em outra conexão. Entre novamente.",
    )
}

fn reserva_vencida() -> Erro {
    Erro::novo(
        "ReservaExpirada",
        "A reserva expirou. Abra a versão atual do cadastro antes de salvar.",
    )
}

impl Situacao {
    fn limpar(&mut self, agora: Instant) {
        self.sessoes.retain(|id, s| {
            let fica = s.prazo > agora || s.tarefa.is_some();
            if !fica {
                // Fecha no log o "fase=queda" do servidor: o computador não voltou a tempo.
                let motivo = if s.conexao.is_none() { "queda" } else { "sem_pong" };
                crate::registro::info(
                    "servidor",
                    &format!("sessao={id} fase=expirou motivo={motivo}"),
                );
            }
            fica
        });
    }

    fn conectar(
        &mut self,
        id: u32,
        conexao: u32,
        dispositivo: &str,
        usuario: &Usuario,
        agora: Instant,
    ) -> Res<()> {
        self.limpar(agora);
        let s = self.sessoes.entry(id).or_insert_with(|| Sessao {
            conexao: None,
            dispositivo: dispositivo.into(),
            operador: usuario.login.clone(),
            aberta: segundos(),
            contato: segundos(),
            prazo: agora + prazo_conectada(),
            prestador: None,
            tarefa: None,
            reservas: BTreeMap::new(),
        });
        // Uma operação da conexão anterior pode continuar rodando: a resposta dela fica guardada
        // (`servidor_respostas`) e o computador a busca nesta conexão nova.
        s.conexao = Some(conexao);
        s.contato = segundos();
        s.prazo = agora + prazo_conectada();
        Ok(())
    }

    fn reservar(&mut self, id: u32, pedidos: &[(Recurso, Acesso)], agora: Instant) -> Res<String> {
        self.limpar(agora);
        let mut impedimentos = BTreeMap::<String, usize>::new();
        for (recurso, acesso) in pedidos {
            let outras = self
                .sessoes
                .iter()
                .filter(|(dono, s)| {
                    **dono != id
                        && s.reservas.iter().any(|(outro, reserva)| {
                            recurso.conflita(*acesso, outro, reserva.acesso)
                        })
                })
                .count();
            if outras > 0 {
                impedimentos.insert(recurso.descricao(), outras);
            }
        }
        if !impedimentos.is_empty() {
            self.conflitos = self.conflitos.saturating_add(1);
            let lista = impedimentos
                .iter()
                .map(|(nome, n)| format!("{nome} em uso por {n} sessão(ões)"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(Erro::novo(
                "RecursoEmUso",
                format!("Não foi possível reservar: {lista}."),
            ));
        }
        let s = self.sessoes.get_mut(&id).ok_or_else(invalida)?;
        let ficha = hex::encode(crate::chaves::aleatorio(16));
        for (recurso, acesso) in pedidos {
            s.reservas.insert(
                recurso.clone(),
                Reserva {
                    acesso: *acesso,
                    ficha: ficha.clone(),
                },
            );
        }
        Ok(ficha)
    }
}

impl Sessoes {
    fn estado(&self) -> std::sync::MutexGuard<'_, Situacao> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn conectar(
        &self,
        id: u32,
        conexao: u32,
        dispositivo: &str,
        usuario: &Usuario,
    ) -> Res<()> {
        self.estado()
            .conectar(id, conexao, dispositivo, usuario, Instant::now())
    }

    pub(crate) fn contato(&self, id: u32, conexao: u32) -> Res<()> {
        let agora = Instant::now();
        let mut estado = self.estado();
        estado.limpar(agora);
        let s = estado
            .sessoes
            .get_mut(&id)
            .filter(|s| s.conexao == Some(conexao))
            .ok_or_else(invalida)?;
        s.contato = segundos();
        s.prazo = agora + prazo_conectada();
        Ok(())
    }

    /// A conexão da sessão caiu: ela espera o computador pela tolerância a quedas. Falso se a
    /// sessão já tinha saído ou passado para outra conexão.
    pub(crate) fn desconectar(&self, id: u32, conexao: u32) -> bool {
        if let Some(s) = self
            .estado()
            .sessoes
            .get_mut(&id)
            .filter(|s| s.conexao == Some(conexao))
        {
            s.conexao = None;
            s.prazo = Instant::now() + tolerancia();
            return true;
        }
        false
    }

    pub(crate) fn atividade(
        &self,
        id: u32,
        conexao: u32,
        metodo: &'static str,
    ) -> Res<Atividade<'_>> {
        let agora = Instant::now();
        let mut estado = self.estado();
        estado.limpar(agora);
        let s = estado
            .sessoes
            .get_mut(&id)
            .filter(|s| s.conexao == Some(conexao))
            .ok_or_else(invalida)?;
        s.contato = segundos();
        s.prazo = agora + prazo_conectada();
        s.tarefa = Some(metodo);
        Ok(Atividade { sessoes: self, id })
    }

    pub(crate) fn selecionar(&self, id: u32, prestador: Option<&str>) -> Res<()> {
        let mut estado = self.estado();
        if let Some(p) = prestador {
            // A nova seleção só substitui a anterior depois que a nova reserva for concedida.
            estado.reservar(
                id,
                &[(Recurso::Prestador(p.into()), Acesso::Compartilhado)],
                Instant::now(),
            )?;
        }
        let s = estado.sessoes.get_mut(&id).ok_or_else(invalida)?;
        s.prestador = prestador.map(str::to_owned);
        s.reservas.retain(|recurso, reserva| {
            prestador == Some(recurso.prestador())
                && (reserva.acesso == Acesso::Exclusivo || matches!(recurso, Recurso::Prestador(_)))
        });
        Ok(())
    }

    pub(crate) fn reservar(&self, id: u32, recurso: Recurso) -> Res<String> {
        self.estado()
            .reservar(id, &[(recurso, Acesso::Exclusivo)], Instant::now())
    }

    pub(crate) fn conferir(&self, id: u32, recurso: &Recurso, ficha: Option<&str>) -> Res<()> {
        let mut estado = self.estado();
        let s = estado.sessoes.get(&id).ok_or_else(invalida)?;
        match (s.reservas.get(recurso), ficha) {
            (Some(r), Some(ficha)) if r.ficha == ficha && r.acesso == Acesso::Exclusivo => Ok(()),
            // O protocolo anterior obtém exclusividade somente durante a gravação.
            (None, None) => estado
                .reservar(id, &[(recurso.clone(), Acesso::Exclusivo)], Instant::now())
                .map(|_| ()),
            _ => Err(reserva_vencida()),
        }
    }

    pub(crate) fn liberar(&self, id: u32, recurso: &Recurso, ficha: Option<&str>) {
        if let Some(s) = self.estado().sessoes.get_mut(&id)
            && s.reservas
                .get(recurso)
                .is_some_and(|r| ficha.is_none_or(|f| r.ficha == f))
        {
            s.reservas.remove(recurso);
        }
    }

    pub(crate) fn encerrar(&self, id: u32) {
        self.estado().sessoes.remove(&id);
    }

    pub(crate) fn painel(&self) -> Value {
        let agora = Instant::now();
        let mut estado = self.estado();
        estado.limpar(agora);
        let sessoes: Vec<_> = estado.sessoes.iter().map(|(id, s)| json!({
            "id": id, "conexao": s.conexao, "dispositivo": s.dispositivo,
            "operador": s.operador, "prestador": s.prestador,
            "aberta": s.aberta, "ultimo_contato": s.contato, "tarefa": s.tarefa,
            "validade_segundos": s.prazo.saturating_duration_since(agora).as_secs(),
            "recursos": s.reservas.iter().map(|(recurso, reserva)| json!({
                "nome": recurso.descricao(), "exclusiva": reserva.acesso == Acesso::Exclusivo,
            })).collect::<Vec<_>>(),
        })).collect();
        json!({"sessoes": sessoes, "conflitos": estado.conflitos})
    }
}

pub(crate) struct Atividade<'a> {
    sessoes: &'a Sessoes,
    id: u32,
}

impl Drop for Atividade<'_> {
    fn drop(&mut self) {
        if let Some(s) = self.sessoes.estado().sessoes.get_mut(&self.id) {
            s.tarefa = None;
            let prazo = if s.conexao.is_some() { prazo_conectada() } else { tolerancia() };
            s.prazo = Instant::now() + prazo;
        }
    }
}
