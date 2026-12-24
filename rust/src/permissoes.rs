//! Permissões por nível: catálogo fechado, herança por máximo e sessão autenticada.
use crate::{
    banco,
    contexto_cliente::{Guarda, PorCliente},
    erro::{Erro, Res},
    usuarios,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::OnceLock,
    time::{Duration, Instant},
};

pub const META: &str = "seguranca.permissoes_nivel.v1";
const EDITAR_PERFIL: &str = "usuarios.permissoes";
const TROCAR_MESTRA: &str = "config.senha_mestra";
const DURACAO: Duration = Duration::from_secs(300);
static SESSAO: PorCliente<Option<Sessao>> = PorCliente::novo();

#[cfg(any(windows, feature = "servidor"))]
pub(crate) fn esquecer_cliente(pid: u32) {
    SESSAO.esquecer(pid);
}

struct Sessao {
    operador: usuarios::Usuario,
    autorizacoes: Vec<Autorizacao>,
    pendentes: BTreeMap<String, Autorizacao>,
    inicio: Instant,
}

struct Autorizacao {
    chave: String,
    usuario: usuarios::Usuario,
    nivel_autorizado: i64,
    inicio: Instant,
    token: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct Regra {
    pub id: String,
    pub rotulo: String,
    pub pai: String,
    pub padrao: i64,
    pub fixo: bool,
    pub metodos: Vec<String>,
}
pub fn catalogo() -> &'static [Regra] {
    static CATALOGO: OnceLock<Vec<Regra>> = OnceLock::new();
    CATALOGO.get_or_init(|| {
        serde_json::from_str(include_str!("../recursos/permissoes.json"))
            .expect("catálogo compilado inválido")
    })
}

fn sessao() -> Res<Guarda<'static, Option<Sessao>>> {
    SESSAO
        .lock()
        .map_err(|_| Erro::runtime("Sessão indisponível"))
}

pub(crate) fn definir_sessao(operador: Option<&usuarios::Usuario>) -> Res<()> {
    *sessao()? = operador.cloned().map(|operador| Sessao {
        operador,
        autorizacoes: Vec::new(),
        pendentes: BTreeMap::new(),
        inicio: Instant::now(),
    });
    Ok(())
}

#[cfg(windows)]
pub(crate) fn sessao_autenticada() -> bool {
    sessao().is_ok_and(|sessao| sessao.as_ref().is_some_and(|s| usuario_atual(&s.operador).is_ok()))
}

pub fn limpar_autorizacoes() {
    if let Ok(mut sessao) = sessao() {
        if let Some(sessao) = sessao.as_mut() {
            sessao.autorizacoes.clear();
            sessao.pendentes.clear();
        }
    }
}

fn usuario_atual(u: &usuarios::Usuario) -> Res<usuarios::Usuario> {
    let atual = usuarios::por_id(u.id)?;
    conferir_usuario_atual(u, atual)
}

fn conferir_usuario_atual(u: &usuarios::Usuario, atual: usuarios::Usuario) -> Res<usuarios::Usuario> {
    if atual.login == u.login && atual.ativo {
        Ok(atual)
    } else {
        Err(Erro::valor("Usuário da sessão não está ativo."))
    }
}

fn sessao_ativa(sessao: &Option<Sessao>) -> Res<&Sessao> {
    sessao
        .as_ref()
        .ok_or_else(|| Erro::valor("Entre no programa para continuar."))
}

pub(crate) fn exigir_prestador_da_sessao(prestador: &str) -> Res<()> {
    let operador = operador_atual()?;
    exigir_prestador(&operador, prestador)
}

fn exigir_prestador(operador: &usuarios::Usuario, prestador: &str) -> Res<()> {
    let documento = crate::cofre::so_doc(prestador);
    if documento.is_empty() {
        return Err(Erro::valor("Selecione um prestador."));
    }
    if !operador.is_master()
        && !usuarios::prestadores_permitidos(operador)?.iter().any(|p| p == &documento)
    {
        return Err(Erro::valor("Este prestador não está liberado para o seu usuário."));
    }
    Ok(())
}

/// A API remota não aceita elevação temporária por senha de outro operador.
#[cfg(feature = "servidor")]
pub(crate) fn autorizar_tomador_remoto(prestador: &str, escrita: Option<&str>) -> Res<()> {
    autorizar_tomador_remoto_em(&banco::conn()?, prestador, escrita)
}

#[cfg(feature = "servidor")]
pub(crate) fn autorizar_tomador_remoto_em(
    con: &rusqlite::Connection,
    prestador: &str,
    escrita: Option<&str>,
) -> Res<()> {
    let esperado = operador_da_sessao()?;
    let operador = conferir_usuario_atual(&esperado, usuarios::por_id_em(con, esperado.id)?)?;
    if prestador.is_empty() {
        return Err(Erro::valor("Selecione um prestador."));
    }
    if operador.is_master() {
        return Ok(());
    }
    let vinculado: bool = con.query_row(
        "SELECT EXISTS(SELECT 1 FROM usuario_prestadores WHERE usuario_id = ?1 AND prestador = ?2)",
        rusqlite::params![operador.id, prestador],
        |r| r.get(0),
    )?;
    if !vinculado {
        return Err(Erro::valor("Este prestador não está liberado para o seu usuário."));
    }
    let niveis = interpretar_niveis(&banco::get_meta_em(con, META)?)?;
    verificar_niveis_tomador(operador.nivel, &niveis, escrita)
}

#[cfg(feature = "servidor")]
pub(crate) fn verificar_niveis_tomador(
    nivel_operador: i64, niveis: &BTreeMap<String, i64>, escrita: Option<&str>,
) -> Res<()> {
    for regra in std::iter::once("clientes.consultar").chain(escrita) {
        let nivel = efetivo(regra, niveis)?;
        if nivel_operador < nivel {
            return Err(Erro::novo("PermissaoNegada", format!("Esta ação exige nível {nivel} ou superior.")));
        }
    }
    Ok(())
}

pub(crate) fn operador_id() -> Option<i64> {
    sessao().ok()?.as_ref().map(|s| s.operador.id)
}

pub(crate) fn operador_atual() -> Res<usuarios::Usuario> {
    usuario_atual(&operador_da_sessao()?)
}

pub(crate) fn operador_da_sessao() -> Res<usuarios::Usuario> {
    let s = sessao()?;
    Ok(sessao_ativa(&s)?.operador.clone())
}

pub(crate) fn exigir_conta_propria(id: i64) -> Res<()> {
    if operador_atual()?.id != id {
        return Err(Erro::valor("Esta opção pertence à conta em uso."));
    }
    Ok(())
}

pub(crate) fn checar_escopo(metodo: &str, args: &Value) -> Res<()> {
    use crate::despacho::{inteiro, texto};

    match metodo {
        "cofre.nota_por_id" | "cofre.xml_da_nota" => {
            operador_atual()?;
        }
        "cadastro.delete_prestador" => {
            exigir_prestador_da_sessao(texto(args, "documento")?)?;
        }
        "cadastro.ultimo_prestador" | "cadastro.guardar_ultimo_prestador" => {
            exigir_conta_propria(inteiro(args, "usuario_id")?)?;
            if metodo == "cadastro.guardar_ultimo_prestador" {
                exigir_prestador_da_sessao(texto(args, "documento")?)?;
            }
        }
        "usuarios.set_foto" | "usuarios.set_foto_rgba" | "usuarios.get_foto" => {
            exigir_conta_propria(inteiro(args, "usuario_id")?)?;
        }
        "usuarios.prestadores_vinculados" => {
            let id = inteiro(args, "usuario_id")?;
            if operador_atual()?.id != id {
                exigir("usuarios.prestadores")?;
            }
        }
        "usuarios.esquecer_prestador" => exigir_prestador_da_sessao(texto(args, "prestador")?)?,
        "segredos.tem_cert_pfx" => {
            let cert = texto(args, "cert")?;
            let dono = cert.split_once('@').map_or(cert, |(dono, _)| dono);
            exigir_prestador_da_sessao(dono)?;
        }
        // Gerir vínculos é uma operação administrativa global.
        "usuarios.vincular_prestador" | "usuarios.desvincular_prestador" => {}
        _ => {
            for campo in ["prestador", "dono"] {
                if let Some(doc) = args[campo].as_str() {
                    if doc.is_empty() && matches!(metodo,
                        "cadastro.servico_validate" | "emissao.list_pendentes"
                        | "emissao.count_pendentes" | "emissao.ambiente_from_xml"
                        | "consulta.page_nfse_index" | "consulta.count_nfse_index"
                        | "banco.get_meta")
                    {
                        continue;
                    }
                    exigir_prestador_da_sessao(doc)?;
                }
            }
        }
    }
    Ok(())
}
/// As regras (ou o módulo inteiro) que não existiam na primeira versão publicada. Regra nova entra aqui:
/// sem isso, o perfil exportado antes dela é recusado na importação.
const ENTRARAM_DEPOIS: [&str; 15] = [
    "ajuda.logs",
    "clientes.exportar",
    "clientes.importar",
    "cofre.rebuscar",
    "config.backup.automatico",
    "config.emissao",
    "config.geral",
    "config.logs",
    "config.tabelas",
    "config.tabelas.escolher",
    "dashboard",
    "emitir.data_emissao",
    "emitir.vincular_pagamento",
    "lotes",
    "pagamentos",
];

pub fn validar(v: &Value) -> Res<BTreeMap<String, i64>> {
    if v["formato"] != "baiacu-permissoes" || v["versao"] != 1 {
        return Err(Erro::valor("Formato de permissões incompatível."));
    }
    let valores = v["niveis"]
        .as_object()
        .ok_or_else(|| Erro::valor("Lista de permissões ausente."))?;
    let defs = catalogo();
    let mut result = BTreeMap::new();
    for (key, value) in valores {
        let regra = defs
            .iter()
            .find(|r| r.id == *key)
            .ok_or_else(|| Erro::valor(format!("Permissão desconhecida: {key}")))?;
        let level = value
            .as_i64()
            .filter(|n| (1..=4).contains(n))
            .ok_or_else(|| Erro::valor(format!("Nível inválido em {key}")))?;
        if regra.fixo && level != 4 {
            return Err(Erro::valor(format!("{} exige nível 4.", regra.rotulo)));
        }
        result.insert(key.clone(), level);
    }
    for regra in defs {
        if result.contains_key(&regra.id) {
            continue;
        }
        // O perfil exportado de uma versão anterior usa o mesmo formato: o que ainda não existia nela
        // entra com o nível padrão.
        let raiz = regra.id.split('.').next().unwrap_or_default();
        if ENTRARAM_DEPOIS.contains(&regra.id.as_str()) || ENTRARAM_DEPOIS.contains(&raiz) {
            result.insert(regra.id.clone(), regra.padrao);
        } else {
            return Err(Erro::valor(
                "O arquivo não contém todas as permissões desta versão.",
            ));
        }
    }
    Ok(result)
}
pub fn niveis() -> Res<BTreeMap<String, i64>> {
    interpretar_niveis(&banco::get_meta(META)?)
}

pub(crate) fn interpretar_niveis(raw: &str) -> Res<BTreeMap<String, i64>> {
    if raw.is_empty() {
        return Ok(catalogo()
            .iter()
            .map(|r| (r.id.clone(), r.padrao))
            .collect());
    }
    let value: Value = serde_json::from_str(raw)?;
    if value["formato"] != "baiacu-permissoes" || value["versao"] != 1 {
        return Err(Erro::valor("Perfil de permissões incompatível."));
    }
    let saved = value["niveis"]
        .as_object()
        .ok_or_else(|| Erro::valor("Perfil de permissões inválido."))?;
    let mut merged = BTreeMap::new();
    for r in catalogo() {
        let level = match saved.get(&r.id) {
            Some(v) => v
                .as_i64()
                .filter(|n| (1..=4).contains(n))
                .ok_or_else(|| Erro::valor("Nível salvo inválido."))?,
            None => r.padrao,
        };
        merged.insert(r.id.clone(), if r.fixo { 4 } else { level });
    }
    Ok(merged)
}
pub fn efetivo(key: &str, levels: &BTreeMap<String, i64>) -> Res<i64> {
    let defs = catalogo();
    let mut current = key;
    let mut level = 1;
    loop {
        let d = defs
            .iter()
            .find(|r| r.id == current)
            .ok_or_else(|| Erro::valor(format!("Permissão desconhecida: {current}")))?;
        level = level.max(if d.fixo {
            4
        } else {
            *levels.get(current).unwrap_or(&d.padrao)
        });
        if d.pai.is_empty() {
            break;
        }
        current = &d.pai;
    }
    Ok(level)
}
pub fn minimo(key: &str) -> Res<i64> {
    efetivo(key, &niveis()?)
}

pub(crate) fn autorizador(key: &str, informado: Option<i64>) -> Res<Option<usuarios::Usuario>> {
    let sessao = sessao()?;
    let sessao = sessao_ativa(&sessao)?;
    let operador = usuario_atual(&sessao.operador)?;
    let need = minimo(key)?;
    if key != TROCAR_MESTRA
        && operador.nivel >= need
        && informado.is_none_or(|id| id == operador.id)
    {
        return Ok(Some(operador));
    }
    if key == EDITAR_PERFIL {
        return Ok(None);
    }
    for auth in sessao.autorizacoes.iter().rev() {
        let cobre_acao = key == auth.chave
            || key != TROCAR_MESTRA
                && key
                    .strip_prefix(&auth.chave)
                    .is_some_and(|s| s.starts_with('.'));
        if cobre_acao
            && auth.nivel_autorizado >= need
            && auth.inicio.elapsed() < DURACAO
            && informado.is_none_or(|id| id == auth.usuario.id)
        {
            if let Ok(atual) = usuario_atual(&auth.usuario) {
                if atual.nivel >= need {
                    return Ok(Some(atual));
                }
            }
        }
    }
    Ok(None)
}

pub fn permitido(key: &str) -> Res<bool> {
    Ok(autorizador(key, None)?.is_some())
}
pub fn exigir(key: &str) -> Res<()> {
    if permitido(key)? {
        Ok(())
    } else {
        Err(Erro::novo(
            "PermissaoNegada",
            format!("Esta ação exige nível {} ou superior.", minimo(key)?),
        ))
    }
}
pub(crate) fn autenticar_autorizacao(
    key: &str,
    senha: &str,
) -> Res<(Option<usuarios::Usuario>, bool)> {
    if key == EDITAR_PERFIL {
        exigir(key)?;
    }
    let (operador, inicio) = {
        let s = sessao()?;
        let s = sessao_ativa(&s)?;
        (s.operador.clone(), s.inicio)
    };
    usuario_atual(&operador)?;
    let nivel_autorizado = minimo(key)?;
    let (usuario, ambiguo) = usuarios::autenticar_por_senha(senha, nivel_autorizado)?;
    if let Some(usuario) = &usuario {
        let mut s = sessao()?;
        let sessao = s.as_mut().filter(|s| s.inicio == inicio)
            .ok_or_else(|| Erro::trancado("Entre no Baiacu para continuar."))?;
        sessao
            .autorizacoes
            .retain(|a| a.chave != key && a.inicio.elapsed() < DURACAO);
        sessao.autorizacoes.push(Autorizacao {
            chave: key.into(),
            usuario: usuario.clone(),
            nivel_autorizado,
            inicio: Instant::now(),
            token: None,
        });
        crate::registro::info("autorizacao", &format!(
            "Ação {key} autorizada para o operador #{}. Identidade de quem autorizou: {}.",
            operador.id,
            if ambiguo { "não determinada".into() } else { format!("#{}", usuario.id) },
        ));
    }
    Ok((usuario, ambiguo))
}

const PRAZO_PROPOSTA: Duration = Duration::from_secs(15);

fn preparar_autorizacao(args: &Value) -> Res<Value> {
    use crate::despacho::texto;
    let chave = texto(args, "chave")?;
    // Código de autorização (2 caracteres) seguido da senha, num campo só.
    let credencial = texto(args, "credencial")?;
    let (operador, inicio) = {
        let s = sessao()?;
        let s = sessao_ativa(&s)?;
        (s.operador.clone(), s.inicio)
    };
    let operador = usuario_atual(&operador)?;
    if chave == EDITAR_PERFIL && !operador.is_master() {
        return Err(Erro::valor("Somente o usuário nível 4 logado pode gerir permissões."));
    }
    let iniciado = Instant::now();
    let nivel = minimo(chave)?;
    // O código aponta uma única conta: só a senha dela é calculada, fora da trava da sessão.
    let Some(usuario) = usuarios::autenticar_por_codigo(credencial)?.filter(|u| u.nivel >= nivel)
    else {
        return Ok(Value::Null);
    };
    let token = hex::encode(crate::chaves::aleatorio(24));
    let mut s = sessao()?;
    let s = s.as_mut().filter(|s| s.inicio == inicio)
        .ok_or_else(|| Erro::trancado("Entre no Baiacu para continuar."))?;
    s.pendentes.retain(|_, a| a.inicio.elapsed() < PRAZO_PROPOSTA);
    s.pendentes.insert(token.clone(), Autorizacao {
        chave: chave.into(),
        usuario,
        nivel_autorizado: nivel,
        inicio: iniciado,
        token: Some(token.clone()),
    });
    Ok(json!(token))
}

fn confirmar_autorizacao(args: &Value) -> Res<Value> {
    let token = crate::despacho::texto(args, "token")?;
    let mut s = sessao()?;
    let s = s.as_mut().ok_or_else(|| Erro::trancado("Entre no Baiacu para continuar."))?;
    let mut a = s.pendentes.remove(token)
        .filter(|a| a.inicio.elapsed() < PRAZO_PROPOSTA)
        .ok_or_else(|| Erro::valor("A confirmação expirou. Tente autorizar de novo."))?;
    let operador = usuario_atual(&s.operador)?;
    let usuario = usuario_atual(&a.usuario)?;
    let nivel = minimo(&a.chave)?;
    if nivel > a.nivel_autorizado || usuario.nivel < nivel
        || (a.chave == EDITAR_PERFIL && !operador.is_master())
    {
        return Err(Erro::valor("As permissões mudaram. Tente autorizar de novo."));
    }
    let resultado = json!({"usuario": usuario, "nivel": nivel, "duracao": DURACAO.as_secs()});
    crate::registro::info("autorizacao", &format!(
        "Ação {} autorizada para o operador #{} pelo usuário #{} (nível {}).",
        a.chave, operador.id, usuario.id, usuario.nivel,
    ));
    a.usuario = usuario;
    a.inicio = Instant::now();
    s.autorizacoes.retain(|b| b.chave != a.chave && b.inicio.elapsed() < DURACAO);
    s.autorizacoes.push(a);
    Ok(resultado)
}
pub fn documento(levels: BTreeMap<String, i64>) -> Value {
    json!({"formato":"baiacu-permissoes","versao":1,"niveis":levels})
}
pub fn executar(method: &str, args: &Value) -> Res<Value> {
    match method {
        "permissoes.preparar_autorizacao" => preparar_autorizacao(args),
        "permissoes.confirmar_autorizacao" => confirmar_autorizacao(args),
        "permissoes.cancelar_autorizacao" => {
            let token = crate::despacho::texto(args, "token")?;
            if let Some(s) = sessao()?.as_mut() {
                s.pendentes.remove(token);
                s.autorizacoes.retain(|a| a.token.as_deref() != Some(token));
            }
            Ok(Value::Null)
        }
        "permissoes.carregar" => {
            let sessao = sessao()?;
            usuario_atual(&sessao_ativa(&sessao)?.operador)?;
            Ok(json!({"catalogo":catalogo(),"perfil":documento(niveis()?)}))
        }
        "permissoes.pode" => Ok(json!(permitido(args["chave"].as_str().unwrap_or(""))?)),
        "permissoes.autorizador" => Ok(json!(autorizador(
            args["chave"].as_str().unwrap_or(""),
            None
        )?)),
        "permissoes.limpar_autorizacoes" => {
            limpar_autorizacoes();
            Ok(Value::Null)
        }
        "permissoes.validar" | "permissoes.salvar" => {
            let mut sessao = sessao()?;
            let sessao = sessao
                .as_mut()
                .ok_or_else(|| Erro::valor("Entre no programa para continuar."))?;
            if usuario_atual(&sessao.operador)?.nivel != 4 {
                return Err(Erro::valor(
                    "Somente o usuário nível 4 logado pode gerir permissões.",
                ));
            }
            let levels = validar(&args["perfil"])?;
            let doc = documento(levels);
            if method == "permissoes.salvar" {
                banco::set_meta(META, &serde_json::to_string(&doc)?)?;
                sessao.autorizacoes.clear();
                sessao.pendentes.clear();
                crate::registro::info(
                    "permissoes",
                    "Perfil de permissões por nível alterado pelo master.",
                );
            }
            Ok(doc)
        }
        _ => Err(Erro::valor("Operação de permissões desconhecida.")),
    }
}
pub fn checar_metodo(method: &str, args: &Value) -> Res<()> {
    let origem = args["origem"].as_str().unwrap_or("");
    let regra = match (method, origem) {
        ("usuarios.criar", _) if args.get("criado_por").is_none_or(Value::is_null) => return Ok(()),
        // Preferências desta instalação no modo normal (no modo cliente, a chamada nem passa
        // por aqui: o servidor libera o controle antes).
        ("preferencias.gravar", _) => {
            let chave = args["chave"].as_str().unwrap_or_default();
            // Preferências de cada usuário (animação do login, Notícias vistas): só ele mesmo.
            if let Some(id) = crate::preferencias_locais::usuario_da_preferencia(chave) {
                return exigir_conta_propria(id);
            }
            match crate::preferencias_locais::permissao_para_gravar(chave) {
                Some(regra) => regra,
                None => {
                    return Err(Erro::valor(
                        "Esta preferência não pode ser alterada diretamente.",
                    ));
                }
            }
        }
        ("banco.set_meta", _) => match args["chave"].as_str() {
            Some("ui.pdf_nativo") => "config.pdf",
            Some("ui.animacao_login") => "config.personalizacao",
            Some("ui.minimizar_ao_fechar") => "config.geral",
            _ => {
                return Err(Erro::valor(
                    "Esta preferência não pode ser alterada diretamente.",
                ));
            }
        },
        ("cadastro.save_tomador_form", _) => {
            if let Some(revisao) = args.get("revisao") {
                return exigir(if revisao.is_null() { "clientes.adicionar" } else { "clientes.editar" });
            }
            let prest = crate::despacho::texto(args, "prestador")?;
            let doc = crate::despacho::texto(&args["form"], "documento")?;
            if crate::cadastro::tomador_cadastrado(prest, doc)? {
                "clientes.editar"
            } else {
                "clientes.adicionar"
            }
        }
        ("cofre.xml_por_chave", "substituir") => "consultar.substituir",
        ("cofre.gerar_danfse", "consultar") => "consultar.pdf",
        ("correio.enviar_nfse", "emitir") => "emitir.email",
        ("consulta.cnpj", "prestadores") => "prestadores.consulta",
        // Configurações › Prestador: quem destravou a edição do cadastro pode completá-lo pelo CNPJ.
        ("consulta.cnpj", "config") => "config.prestador",
        ("cadastro.save_servico", "emitir") => "emitir.tributos",
        _ => {
            let Some(regra) = catalogo()
                .iter()
                .find(|r| r.metodos.iter().any(|m| m == method))
            else {
                return Ok(());
            };
            &regra.id
        }
    };
    exigir(regra)?;
    if (method == "cofre.gerar_danfse" && origem == "consultar") || method == "cofre.xml_por_chave"
    {
        let dono = crate::despacho::texto(args, "dono")?;
        let chave = crate::despacho::texto(args, "chave")?;
        if crate::cofre::nota_por_chave(dono, chave)?.is_some_and(|nota| nota.papel != "E") {
            return Err(Erro::valor(
                "Esta ação é exclusiva para notas emitidas pelo prestador.",
            ));
        }
    }
    Ok(())
}

pub fn validar_actor(chave: &str, actor: usuarios::Usuario) -> Res<usuarios::Usuario> {
    autorizador(chave, Some(actor.id))?
        .ok_or_else(|| Erro::valor("O usuário informado não autenticou esta operação."))
}

pub fn usuario_alvo(alvo: usuarios::Usuario) -> Res<usuarios::Usuario> {
    let operador = {
        let sessao = sessao()?;
        usuario_atual(&sessao_ativa(&sessao)?.operador)?
    };
    if alvo.id != operador.id {
        exigir("usuarios.prestadores")?;
    }
    usuarios::por_id(alvo.id)
}
