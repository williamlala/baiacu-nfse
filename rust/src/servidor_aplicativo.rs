//! Operações compartilhadas com o aplicativo. Caminhos da estação são tratados
//! no cliente e só o conteúdo autorizado atravessa a conexão.
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::Path,
    sync::{Mutex, PoisonError},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{
    despacho,
    erro::{Erro, Res},
    permissoes,
    servidor_transferencias::{self as transferencias, Dono},
};

/// Teto do arquivo que vai inteiro na resposta: o Modo Cliente até a 1.1.1.1 (que não pede a
/// ficha) e a DANFSe para ver. Com a ficha, o arquivo não tem teto (ver servidor_transferencias).
const LIMITE_ARQUIVO: usize = 32 * 1024 * 1024;
/// Pedaço que o Modo Cliente pede quando não diz o tamanho.
const PEDACO_PADRAO: usize = 4 * 1024 * 1024;

/// Prestador e ambiente sendo sincronizados agora (por um computador ou pela rodada
/// automática). Dois pedidos do mesmo par não consultam o ADN ao mesmo tempo.
static SINCRONIZANDO: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Pares reservados para uma sincronização; saem da lista quando ela termina.
pub(super) struct Sincronizacao(Vec<(String, String)>);

impl Drop for Sincronizacao {
    fn drop(&mut self) {
        let mut lista = SINCRONIZANDO.lock().unwrap_or_else(PoisonError::into_inner);
        lista.retain(|par| !self.0.contains(par));
    }
}

/// Reserva os pares. `todos`: só reserva se nenhum estiver em andamento (pedido de um
/// computador); senão reserva os que estiverem livres (rodada automática).
pub(super) fn reservar_sincronizacao(pares: &[(String, String)], todos: bool) -> Option<Sincronizacao> {
    let mut lista = SINCRONIZANDO.lock().unwrap_or_else(PoisonError::into_inner);
    let livres: Vec<(String, String)> = pares
        .iter()
        .filter(|par| !lista.contains(par))
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if todos && livres.len() < pares.iter().collect::<HashSet<_>>().len() {
        return None;
    }
    lista.extend(livres.iter().cloned());
    Some(Sincronizacao(livres))
}

fn pares_de(args: &Value, metodo: &str) -> Vec<(String, String)> {
    let par = |v: &Value| Some((v.get(0)?.as_str()?.to_owned(), v.get(1)?.as_str()?.to_owned()));
    if metodo == "cofre.sincronizar" {
        return [args["dono"].as_str().zip(args["amb"].as_str())]
            .into_iter()
            .flatten()
            .map(|(d, a)| (d.to_owned(), a.to_owned()))
            .collect();
    }
    args["pares"].as_array().map_or_else(Vec::new, |l| l.iter().filter_map(par).collect())
}

pub(crate) fn executar(sessao: u32, dispositivo: &str, pedido: &Value, avisar: despacho::Avisar) -> Res<Value> {
    let metodo = despacho::texto(pedido, "metodo")?;
    let dono = Dono::Sessao { sessao, dispositivo: dispositivo.to_owned() };
    // Um pedido grande (um lote importado) chega antes, aos pedaços; aqui vem só a ficha.
    let mut args = match pedido["parametros_ficha"].as_str() {
        Some(ficha) => parametros_enviados(ficha, &dono)?,
        None => pedido.get("parametros").cloned(),
    }
    .filter(Value::is_object)
    .ok_or_else(|| Erro::valor("Parâmetros inválidos."))?;
    let operador = permissoes::operador_atual()?;
    if let Some(resposta) = transferencia(metodo, &args, &dono)? {
        return Ok(json!({"ok": {"valor": resposta}}));
    }

    if metodo == "autorizar_local" {
        let alvo = despacho::texto(&args, "metodo")?;
        if !matches!(
            alvo,
            "atualizacao.configurar"
                | "atualizacao.verificar"
                | "atualizacao.baixar"
                | "atualizacao.instalar"
                | "atualizacao.pelo_instalador"
                | "exportacao.zip_anexar"
        ) {
            return Err(Erro::valor("Operação local desconhecida."));
        }
        permissoes::checar_metodo(alvo, &args)?;
        return Ok(json!({"ok": {"valor": null}}));
    }

    // Regras do painel do servidor: valem para todos os computadores.
    let regras = crate::servidor_regras::atuais();
    match metodo {
        "servidor.regras" => return Ok(json!({"ok": {"valor": regras.json()}})),
        "cofre.config" => {
            return Ok(json!({"ok": {"valor": serde_json::to_value(regras.config_do_cofre())?}}));
        }
        "cofre.salvar_config" => {
            return Err(Erro::novo(
                "ConfiguradoNoServidor",
                "A sincronização do Cofre é configurada no Baiacu NFS-e Server.",
            ));
        }
        "cofre.alvos" => {
            let prestador = despacho::texto(&args, "prestador_em_uso")?;
            permissoes::exigir_prestador_da_sessao(prestador)?;
            let gravado = crate::cadastro::get_ambiente(prestador)?;
            // Cada computador sincroniza o ambiente em que está, se o servidor não o fixou.
            let em_uso = args["ambiente_em_uso"]
                .as_str()
                .filter(|a| !regras.ambiente_fixo && crate::cadastro::ambiente_rotulo(a).is_some())
                .unwrap_or(&gravado);
            let pares: Vec<[String; 2]> = crate::cofre::ambientes_de(&regras.config_do_cofre(), em_uso)
                .into_iter()
                .map(|amb| [prestador.to_owned(), amb])
                .collect();
            return Ok(json!({"ok": {"valor": pares}}));
        }
        "emissao.conferir_numeracao" if regras.ambiente_fixo && args["aplicar"] == true => {
            return Err(Erro::novo(
                "AmbienteFixo",
                "O servidor mantém ambiente, série e número iguais em todos os computadores.",
            ));
        }
        "cadastro.set_ambiente" | "cadastro.salvar_numeracao" | "cadastro.set_serie" | "cadastro.set_proximo_dps"
            if regras.ambiente_fixo =>
        {
            return Err(Erro::novo(
                "AmbienteFixo",
                "O servidor mantém ambiente, série e número iguais em todos os computadores.",
            ));
        }
        _ => {}
    }
    let mut _sincronizacao = None;
    if matches!(metodo, "cofre.sincronizar" | "cofre.sincronizar_varios") {
        if !regras.sincronizacao_manual {
            return Err(Erro::novo(
                "SincronizacaoDesativada",
                "A sincronização do Cofre pelos computadores está desativada no servidor.",
            ));
        }
        // O servidor decide: consulta recente não se repete (ver cofre::sincronizar).
        if let Some(a) = args.as_object_mut() {
            a.remove("forcar");
        }
        let pares = pares_de(&args, metodo);
        match reservar_sincronizacao(&pares, true) {
            Some(reserva) => _sincronizacao = Some(reserva),
            None if metodo == "cofre.sincronizar_varios" => {
                return Ok(json!({"ok": {"valor": {
                    "feitos": [], "erros": [], "recentes": 0, "sem_rede": "", "cancelado": false,
                    "novas": 0, "emitidas": 0, "recebidas": 0, "outras": 0, "eventos": 0,
                    "quarentena": 0, "limite": false, "em_andamento": true,
                }}}));
            }
            None => {
                return Err(Erro::novo(
                    "CofreEmAndamento",
                    "O servidor já está sincronizando este prestador. Tente de novo em instantes.",
                ));
            }
        }
    }
    if matches!(
        metodo,
        "emissao.enqueue_pendente" | "emissao.arquivar_dps_descartada"
    ) {
        let prestador = despacho::texto(&args, "prestador")?.to_owned();
        let exc = args["exc"]
            .as_object_mut()
            .ok_or_else(|| Erro::valor("Informe a transmissão pendente."))?;
        let recibo = exc
            .remove("_recibo_servidor")
            .and_then(|r| r.as_str().and_then(|s| hex::decode(s).ok()));
        let esperado = recibo_pendencia(sessao, &prestador, &args["exc"])?;
        if !recibo
            .as_deref()
            .is_some_and(|r| r.len() == esperado.len() && openssl::memcmp::eq(r, &esperado))
        {
            return Err(Erro::valor(
                "Esta transmissão pendente não pertence à sessão ativa.",
            ));
        }
    }

    let entrada = match metodo {
        // O Baiacu pelo navegador não lê certificados na página: o servidor confere as
        // identidades do arquivo enviado (o programa do Windows faz isso no próprio computador).
        "cadastro.inspect_certificate"
        | "cadastro.create_prestador_com_certificado"
        | "cadastro.import_certificate"
        | "cadastro.import_certificate_procurador" => Some(("caminho", "certificado.pfx")),
        "clientes.previa_importacao" | "clientes.importar_planilha" => {
            Some(("origem", "clientes.xlsx"))
        }
        _ => None,
    };
    let destino = match metodo {
        // O formato vem do nome que a pessoa escolheu ao salvar.
        "clientes.modelo_planilha" | "clientes.exportar_planilha"
            if nome_sugerido(pedido, "").to_lowercase().ends_with(".csv") => Some("exportacao.csv"),
        "clientes.modelo_planilha" | "clientes.exportar_planilha" | "exportacao.xlsx" => {
            Some("exportacao.xlsx")
        }
        "exportacao.csv" => Some("exportacao.csv"),
        "exportacao.pdf" => Some("exportacao.pdf"),
        "exportacao.xmls_zip"
        | "exportacao.cofre_zip"
        | "exportacao.lotes_zip"
        | "backup.fazer"
        | "registro.exportar_suporte" => Some("exportacao.zip"),
        _ => None,
    };

    if metodo == "usuarios.criar" && args["criado_por"].is_null() {
        return Err(Erro::valor("Informe o usuário responsável pelo cadastro."));
    }
    if matches!(metodo, "backup.fazer" | "registro.exportar_suporte") {
        if !operador.is_master() {
            return Err(Erro::novo(
                "PermissaoNegada",
                "Esta ação exige um usuário nível 4.",
            ));
        }
    }
    if entrada.is_none() && destino.is_none() && !permitido(metodo) {
        return Err(Erro::novo(
            "OperacaoIndisponivel",
            "Esta operação precisa ser feita no Baiacu instalado no servidor.",
        ));
    }
    if regras.ambiente_fixo && matches!(metodo, "emissao.emitir" | "lotes.iniciar") {
        conferir_ambiente(&args)?;
    }

    // O computador que sabe buscar o arquivo por ficha (desde a 1.1.1.2) recebe a ficha; os
    // anteriores recebem o arquivo inteiro na resposta, até LIMITE_ARQUIVO.
    let por_ficha = destino.is_some() && pedido["transferencia"] == true;
    if por_ficha {
        transferencias::conferir_espaco()?;
    }
    let pasta = if entrada.is_some() || destino.is_some() {
        let mut modelo = tempfile::Builder::new();
        modelo.prefix("baiacu-arquivo-");
        Some(if por_ficha { modelo.tempdir_in(transferencias::pasta())? } else { modelo.tempdir()? })
    } else {
        None
    };
    if let Some(((campo, nome), pasta)) = entrada.zip(pasta.as_ref()) {
        let mut local = pasta.path().join(nome);
        if let Some(ficha) = pedido["arquivo_ficha"].as_str() {
            // Arquivo grande: chegou antes, aos pedaços (`transferencia.enviar`).
            let enviado = transferencias::tirar_envio(ficha, &dono)?;
            if fs::rename(&enviado, &local).is_err() {
                let copia = fs::copy(&enviado, &local);
                let _ = fs::remove_file(&enviado);
                copia?;
            }
        } else {
            let dados = STANDARD
                .decode(despacho::texto(pedido, "arquivo")?)
                .map_err(|_| Erro::valor("O arquivo enviado é inválido."))?;
            fs::write(&local, dados)?;
        }
        // A planilha pode ser .xlsx, .xls, .ods ou CSV, e o pedido não diz qual: vale o conteúdo.
        if campo == "origem" {
            let mut inicio = Vec::new();
            fs::File::open(&local)?.take(256).read_to_end(&mut inicio)?;
            let certo = local.with_extension(crate::planilha::extensao_pelo_conteudo(&inicio));
            if certo != local {
                fs::rename(&local, &certo)?;
                local = certo;
            }
        }
        args[campo] = caminho_json(&local);
    }
    let saida = destino
        .zip(pasta.as_ref())
        .map(|(nome, p)| p.path().join(nome));
    if let Some(local) = &saida {
        args["destino"] = caminho_json(local);
    }

    let mut valor = despacho::chamar_servidor(metodo, &args, avisar);
    if valor.get("erro").is_some() {
        if let Some(dados) = valor["erro"]["dados"].as_object_mut() {
            dados.remove("log_path");
        }
        // O disco do servidor encheu no meio da geração: o motivo claro no lugar do erro cru.
        if por_ficha && let Some(sem_espaco) = transferencias::sem_espaco() {
            return Ok(despacho::envelope(Err(sem_espaco)));
        }
        if valor["erro"]["tipo"] == "TransmissionPending"
            && let Some(prestador) = args["prestador"].as_str()
        {
            let dados = &mut valor["erro"]["dados"];
            if dados.is_object() {
                let recibo = recibo_pendencia(sessao, prestador, dados)?;
                dados["_recibo_servidor"] = json!(hex::encode(recibo));
            }
        }
        let erro = &valor["erro"];
        // O tipo e os dados de uma decisão de transmissão fazem parte do protocolo.
        return Ok(json!({"erro": erro}));
    }
    let valor = &valor["ok"];
    if por_ficha && let Some(local) = saida.as_ref().filter(|l| l.is_file()) {
        let nome = nome_sugerido(pedido, destino.unwrap_or("arquivo"));
        let ficha = transferencias::criar(local, &nome, dono)?;
        return Ok(json!({"ok": {"valor": valor, "transferencia": ficha.json()}}));
    }
    let arquivo = if let Some(local) = saida {
        local.is_file().then(|| ler_arquivo(&local)).transpose()?
    } else if metodo == "cofre.gerar_danfse" {
        let caminho = valor
            .as_str()
            .ok_or_else(|| Erro::runtime("A DANFSe não foi gerada."))?;
        Some(ler_arquivo(Path::new(caminho))?)
    } else {
        None
    };
    let valor = if metodo == "cofre.gerar_danfse" {
        Value::Null
    } else {
        valor.clone()
    };
    Ok(json!({"ok": {"valor": valor, "arquivo": arquivo}}))
}

/// Os parâmetros de um pedido grande, que chegaram aos pedaços (JSON).
fn parametros_enviados(ficha: &str, dono: &Dono) -> Res<Option<Value>> {
    let caminho = transferencias::tirar_envio(ficha, dono)?;
    let lido = fs::read(&caminho);
    let _ = fs::remove_file(&caminho);
    let valor: Value =
        serde_json::from_slice(&lido?).map_err(|_| Erro::valor("Os dados enviados estão incompletos. Tente de novo."))?;
    Ok(Some(valor))
}

/// Os pedidos das transferências por ficha (o computador busca o arquivo gerado). Nulo: não é
/// uma delas.
fn transferencia(metodo: &str, args: &Value, dono: &Dono) -> Res<Option<Value>> {
    let ficha = || despacho::texto(args, "ficha");
    Ok(Some(match metodo {
        // Um pedaço do arquivo, a partir de `inicio`: o Modo Cliente grava direto no disco e,
        // depois de uma queda, continua do último byte gravado.
        "transferencia.ler" => {
            let inicio = args["inicio"].as_u64().unwrap_or(0);
            let tamanho = args["tamanho"].as_u64().map_or(PEDACO_PADRAO, |t| t as usize);
            let (dados, total) = transferencias::ler(ficha()?, dono, inicio, tamanho)?;
            json!({"dados": STANDARD.encode(dados), "tamanho": total})
        }
        "transferencia.fim" => json!(transferencias::encerrar(ficha()?, dono, "concluida")),
        // Envio aos pedaços (arquivo ou pedido grande): a ficha, depois cada pedaço em ordem.
        "transferencia.preparar_envio" => {
            transferencias::conferir_espaco()?;
            let total = args["total"].as_u64().unwrap_or(0);
            json!({"ficha": transferencias::criar_envio_de(total, dono.clone())?})
        }
        "transferencia.enviar" => {
            let inicio = args["inicio"].as_u64().unwrap_or(0);
            let dados = STANDARD
                .decode(despacho::texto(args, "dados")?)
                .map_err(|_| Erro::valor("Pedaço do arquivo inválido."))?;
            let (recebido, total) = transferencias::gravar_envio(ficha()?, dono, inicio, &dados)?;
            json!({"recebido": recebido, "total": total})
        }
        "transferencia.cancelar" => json!(transferencias::encerrar(ficha()?, dono, "cancelada")),
        // O Baiacu pelo navegador junta os relatórios ao .zip das notas aqui, num .zip só (a
        // página não grava no disco do computador). Sem `base`, o .zip começa vazio.
        "transferencia.juntar" => {
            let nome = nome_sugerido(args, "exportacao.zip");
            let base = match args["base"].as_str() {
                Some(base) => base.to_owned(),
                None => {
                    transferencias::conferir_espaco()?;
                    let vazio = tempfile::Builder::new()
                        .prefix("baiacu-arquivo-")
                        .tempfile_in(transferencias::pasta())?
                        .into_temp_path()
                        .keep()
                        .map_err(|e| Erro::from(e.error))?;
                    transferencias::criar(&vazio, &nome, dono.clone())?.ficha
                }
            };
            let mut atual = None;
            for anexo in args["anexos"].as_array().map(Vec::as_slice).unwrap_or_default() {
                let (Some(de), Some(caminho)) = (anexo["ficha"].as_str(), anexo["nome"].as_str()) else {
                    return Err(Erro::valor("Anexo inválido."));
                };
                let arquivo = transferencias::tirar(de, dono)?;
                atual = Some(transferencias::anexar_ao_zip(&base, dono, &arquivo, caminho)?);
            }
            match atual {
                Some(ficha) => ficha.json(),
                None => transferencias::descrever(&base, dono)?.json(),
            }
        }
        _ => return Ok(None),
    }))
}

/// O nome com que o arquivo é baixado: o que a tela mandou (só o nome, sem pasta), ou o padrão.
fn nome_sugerido(pedido: &Value, padrao: &str) -> String {
    let nome: String = pedido["nome"]
        .as_str()
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '<' | '>' | ':' | '|' | '?' | '*'))
        .take(200)
        .collect();
    let nome = nome.trim().trim_matches('.');
    if nome.is_empty() { padrao.to_owned() } else { nome.to_owned() }
}

/// Com o ambiente fixado no servidor, a emissão só segue no ambiente gravado nele (a tela pode
/// ter lido o ambiente antes de o administrador fixá-lo).
fn conferir_ambiente(args: &Value) -> Res<()> {
    let prestador = despacho::texto(args, "prestador")?;
    let pedido = despacho::texto(args, "ambiente")?;
    permissoes::exigir_prestador_da_sessao(prestador)?;
    let atual = crate::cadastro::get_ambiente(prestador)?;
    if pedido == atual {
        return Ok(());
    }
    let nome = crate::cadastro::ambiente_rotulo(&atual).unwrap_or("outro ambiente");
    Err(Erro::novo(
        "AmbienteAlterado",
        format!("O servidor fixou o ambiente de emissão deste prestador em {nome}. Confira e emita de novo."),
    )
    .com_dados(json!({"ambiente": atual})))
}

fn recibo_pendencia(sessao: u32, prestador: &str, dados: &Value) -> Res<Vec<u8>> {
    use openssl::{hash::MessageDigest, pkey::PKey, sign::Signer};
    static CHAVE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let autenticar = || -> Result<Vec<u8>, openssl::error::ErrorStack> {
        let chave = PKey::hmac(CHAVE.get_or_init(|| crate::chaves::aleatorio(32)))?;
        let mut recibo = Signer::new(MessageDigest::sha256(), &chave)?;
        recibo.update(json!([sessao, prestador, dados]).to_string().as_bytes())?;
        recibo.sign_to_vec()
    };
    autenticar().map_err(|_| Erro::runtime("Não foi possível verificar a transmissão pendente."))
}

fn caminho_json(caminho: &Path) -> Value {
    json!(caminho.to_string_lossy())
}

fn ler_arquivo(caminho: &Path) -> Res<String> {
    let mut dados = Vec::new();
    fs::File::open(caminho)?
        .take(LIMITE_ARQUIVO as u64 + 1)
        .read_to_end(&mut dados)?;
    if dados.len() > LIMITE_ARQUIVO {
        return Err(Erro::valor(
            "O arquivo excede 32 MB, limite de recebimento do servidor.",
        ));
    }
    Ok(STANDARD.encode(dados))
}

fn permitido(metodo: &str) -> bool {
    matches!(
        metodo,
        "dashboard.resumo"
            | "dashboard.limite_anual"
            | "dashboard.limite_parametros"
            | "dashboard.salvar_limite_parametros"
            | "permissoes.carregar"
            | "permissoes.validar"
            | "permissoes.salvar"
            | "permissoes.preparar_autorizacao"
            | "permissoes.confirmar_autorizacao"
            | "permissoes.cancelar_autorizacao"
            | "permissoes.limpar_autorizacoes"
            | "banco.destrancado"
            | "registro.registrar"
            | "registro.situacao"
            | "registro.nivel"
            | "registro.sincronizar"
            | "registros.consultar"
            // Notícias do portal (só www.gov.br/nfse, ver noticias.rs): o Baiacu pelo navegador
            // não alcança o gov.br (CORS) e pede ao servidor.
            | "noticias.buscar"
            | "noticias.ler"
            // A nota é montada aqui: vale a hora deste computador, e não a de quem pediu.
            | "relogio.conferir"
            // O que o Modo Cliente do Windows faz no próprio computador e o núcleo do navegador
            // (despacho_local.rs) não tem: valores fixos que a página lê uma vez ao entrar e
            // conferências feitas no clique. Nenhuma toca o banco de outro operador.
            | "cadastro.servico_padrao"
            | "cadastro.prestador_validate"
            | "cadastro.tomador_validate"
            | "cadastro.preencher_prestador"
            | "consulta.municipios"
            | "emissao.canc_motivos"
            | "emissao.subst_motivos"
            | "emissao.subst_campos_imutaveis"
            | "emissao.subst_overrides"
            | "ajuda.info"
            | "doacao.info"
            | "doacao.apos_emissao"
            | "usuarios.validar_senha"
            | "usuarios.validar_credenciais_novas"
            | "backup.nome_sugerido"
            | "backup.tamanhos"
            | "backup.em_andamento"
            | "catalogo.atualizar_tabelas"
            | "redutor.situacao"
            | "redutor.atualizar"
            | "redutor.definir_oficial"
            | "redutor.disponivel"
            | "catalogo.situacao_tabelas"
            | "catalogo.escolher_versao"
            | "catalogo.tabelas_em_uso"
            | "catalogo.recarregar"
            | "cadastro.list_prestadores"
            | "cadastro.list_prestadores_para_vincular"
            | "cadastro.ultimo_prestador"
            | "cadastro.guardar_ultimo_prestador"
            | "cadastro.get_prestador_form"
            | "cadastro.save_prestador_form"
            | "cadastro.create_prestador"
            | "cadastro.delete_prestador"
            | "cadastro.active_cert"
            | "cadastro.cert_info"
            | "cadastro.certificados_vencendo"
            | "cadastro.cert_subject"
            | "cadastro.cert_proprio"
            | "cadastro.cert_da_emissao"
            | "cadastro.tem_senha_do_certificado"
            | "cadastro.delete_certificate"
            | "cadastro.list_certificados"
            | "cadastro.list_procuradores"
            | "cadastro.procuradores_info"
            | "cadastro.read_tributos"
            | "cadastro.save_tributos"
            | "cadastro.tributos_faltando"
            | "cadastro.list_tomadores"
            | "cadastro.get_tomador_form"
            | "cadastro.save_tomador_form"
            | "cadastro.delete_tomador"
            | "cadastro.tomador_cadastrado"
            | "cadastro.tomadores_grupos"
            | "cadastro.get_tomador_grupo"
            | "cadastro.set_tomador_grupo"
            | "cadastro.contatos_tomadores"
            | "cadastro.ultimas_nfse_clientes"
            | "cadastro.list_servicos"
            | "cadastro.get_servico"
            | "cadastro.save_servico"
            | "cadastro.delete_servico"
            | "cadastro.formularios_servicos"
            | "cadastro.list_grupos"
            | "cadastro.add_grupo"
            | "cadastro.rename_grupo"
            | "cadastro.remove_grupo"
            | "cadastro.rtc_required"
            | "cadastro.servico_validate"
            | "cadastro.get_ambiente"
            | "cadastro.set_ambiente"
            | "cadastro.get_serie"
            | "cadastro.get_proximo_dps"
            | "cadastro.salvar_numeracao"
            | "consulta.cep"
            | "consulta.cnpj"
            | "consulta.page_nfse_index"
            | "consulta.count_nfse_index"
            | "usuarios.codigo_proprio"
            | "usuarios.definir_codigo_proprio"
            | "usuarios.conferir_codigo"
            | "usuarios.criar"
            | "usuarios.listar"
            | "usuarios.excluir"
            | "usuarios.definir_ativo"
            | "usuarios.promover"
            | "usuarios.rebaixar"
            | "usuarios.redefinir_codigo"
            | "usuarios.redefinir_senha"
            | "usuarios.trocar_propria_senha"
            | "usuarios.prestadores_permitidos"
            | "usuarios.prestadores_vinculados"
            | "usuarios.vincular_prestador"
            | "usuarios.desvincular_prestador"
            | "usuarios.get_foto"
            | "usuarios.set_foto"
            | "usuarios.set_foto_rgba"
            | "cofre.alvos"
            | "cofre.ambientes_de"
            | "cofre.config"
            | "cofre.salvar_config"
            | "cofre.existe"
            | "cofre.listar"
            | "cofre.resumo"
            | "cofre.intervalos"
            | "cofre.gerar_danfse"
            | "cofre.xml_da_nota"
            | "cofre.xml_por_chave"
            | "cofre.nota_por_id"
            | "cofre.nota_por_chave"
            | "cofre.eventos_da_nota"
            | "cofre.rebuscar_xml"
            | "cofre.substituicoes_pendentes"
            | "cofre.reconciliar_substituicoes"
            | "cofre.sincronizar"
            | "cofre.sincronizar_varios"
            | "cofre.ultima_automatica"
            | "cofre.situacao_protecao"
            | "cofre.recuperacoes"
            | "exportacao.contar_cofre"
            | "correio.get_settings"
            | "correio.save_settings"
            | "correio.testar"
            | "correio.enviar_nfse"
            | "emissao.preview"
            | "emissao.aliquota_municipal"
            | "emissao.estimar_ibs_cbs"
            | "emissao.total_estimado"
            | "emissao.enqueue_pendente"
            | "emissao.arquivar_dps_descartada"
            | "emissao.emitir"
            | "emissao.cancelar_nfse"
            | "emissao.cancelamento_status"
            | "emissao.list_pendentes"
            | "emissao.count_pendentes"
            | "emissao.pendente_xml"
            | "emissao.cancelar_pendente"
            | "emissao.conferir_status_cancelado"
            | "emissao.reenviar_pendente"
            | "emissao.conferir_numeracao"
            | "emissao.pular_numeros_usados"
            | "emissao.subst_pairs"
            | "lotes.avisos_tributacao"
            | "lotes.config_aviso"
            | "lotes.salvar_aviso"
            | "lotes.listar"
            | "lotes.obter"
            | "lotes.salvar"
            | "lotes.excluir"
            | "lotes.execucoes"
            | "lotes.historico"
            | "lotes.iniciar"
            | "lotes.finalizar"
            | "lotes.validar"
            | "lotes.editar_linha"
            | "lotes.remover_falha"
            | "lotes.emitir_linha"
            | "lotes.retransmitir"
            | "lotes.repetido_intervalo"
            | "nucleo.cancelar"
            // Pagamentos: conferido e gravado aqui, numa transação só. Dois computadores não recebem a mesma
            // parcela nem gastam o mesmo crédito (ver pagamentos.rs).
            | "pagamentos.listar"
            | "pagamentos.historico"
            | "pagamentos.conta_da_nota"
            | "pagamentos.salvar_mes"
            | "pagamentos.salvar_conta"
            | "pagamentos.cancelar_conta"
            | "pagamentos.reabrir_conta"
            | "pagamentos.excluir_conta"
            | "pagamentos.resolver_pendencia"
            | "pagamentos.salvar_registro"
            | "pagamentos.renomear_lancamento"
            | "pagamentos.estornar_pagamento"
            | "pagamentos.incluir_credito"
            | "pagamentos.descontar_credito"
    )
}

/// A operação pode ter mudado os pagamentos do prestador: os outros computadores com a tela aberta
/// recarregam.
pub(super) fn muda_pagamentos(metodo: &str, resposta: &Value) -> bool {
    let deu_certo = resposta.get("ok").is_some();
    match metodo {
        "pagamentos.listar" | "pagamentos.historico" | "pagamentos.conta_da_nota" => false,
        // Com pagamento vinculado, a nota emitida ou em contingência (que volta como erro) já entrou.
        "emissao.emitir" => ["/ok/valor/pagamentos", "/erro/dados/pagamentos"]
            .iter()
            .any(|onde| resposta.pointer(onde).is_some_and(|v| !v.is_null())),
        // A recusa da SEFIN também muda: os pagamentos vão para PENDÊNCIAS.
        "emissao.reenviar_pendente" | "emissao.cancelar_pendente" => true,
        "emissao.cancelar_nfse" | "emissao.marcar_substituida" | "cadastro.save_servico"
        | "cadastro.delete_servico" | "cadastro.rename_tomador" => deu_certo,
        _ => deu_certo && metodo.starts_with("pagamentos."),
    }
}

#[cfg(test)]
mod testes_pagamentos {
    use super::{muda_pagamentos, permitido};
    use serde_json::json;

    /// Todo método de Pagamentos passa pelo servidor; o que grava avisa os outros computadores e aparece nas
    /// operações do painel.
    #[test]
    fn pagamentos_passam_pelo_servidor() {
        let certo = json!({"ok": {"valor": {}}});
        let recusado = json!({"erro": {"msg": "O saldo mudou."}});
        for (metodo, grava) in [
            ("listar", false),
            ("historico", false),
            ("conta_da_nota", false),
            ("salvar_mes", true),
            ("salvar_conta", true),
            ("cancelar_conta", true),
            ("reabrir_conta", true),
            ("excluir_conta", true),
            ("resolver_pendencia", true),
            ("salvar_registro", true),
            ("renomear_lancamento", true),
            ("estornar_pagamento", true),
            ("incluir_credito", true),
            ("descontar_credito", true),
        ] {
            let metodo = format!("pagamentos.{metodo}");
            assert!(permitido(&metodo), "{metodo}");
            assert_eq!(muda_pagamentos(&metodo, &certo), grava, "{metodo}");
            assert!(!muda_pagamentos(&metodo, &recusado), "{metodo}");
            assert_eq!(crate::servidor_operacoes::rotulo(&metodo).is_some(), grava, "{metodo}");
        }
        assert!(!permitido("pagamentos.inventado"));
    }

    #[test]
    fn a_emissao_so_avisa_quando_tem_pagamento() {
        let emitir = |resposta| muda_pagamentos("emissao.emitir", &resposta);
        assert!(!emitir(json!({"ok": {"valor": {"official_nfse": {}}}})));
        assert!(!emitir(json!({"ok": {"valor": {"pagamentos": null}}})));
        assert!(emitir(json!({"ok": {"valor": {"pagamentos": {"conta": 1}}}})));
        // Em contingência a emissão volta como erro, com os pagamentos já na conta.
        assert!(emitir(json!({"erro": {"dados": {"pagamentos": {"conta": 1}}}})));
        assert!(muda_pagamentos("emissao.reenviar_pendente", &json!({"erro": {}})));
        assert!(!muda_pagamentos("emissao.cancelar_nfse", &json!({"erro": {}})));
    }
}
