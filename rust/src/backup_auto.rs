//! Backup automático agendado. Com o Baiacu aberto e um usuário logado, a tela pede o backup
//! quando vence o intervalo escolhido (e o programa está parado). Cada backup vai para a pasta
//! escolhida com nome próprio (`backup_auto_<partes>_<data>_<hora>.zip`) e só os mais recentes
//! ficam lá.
//!
//! A configuração e o resultado da última vez ficam no `meta` do dados.db: valem para todos os
//! usuários desta base, e quem estiver com o programa aberto depois do vencimento faz o backup.
//! O `meta` não entra no backup nem na restauração.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::backup::{self, DADOS, NOTAS};
use crate::erro::{Erro, Res};
use crate::{banco, caminhos, registro};

const META_CONFIG: &str = "backup.automatico";
const META_ULTIMO: &str = "backup.automatico.ultimo";
const PREFIXO: &str = "backup_auto_";

/// Intervalos oferecidos, em horas: 6 h, 12 h, 1 dia e 1 semana.
pub const INTERVALOS_HORAS: [i64; 4] = [6, 12, 24, 168];
const MANTER_PADRAO: u32 = 10;
const MANTER_MAX: u32 = 100;

/// Depois de uma falha, o backup é tentado de novo neste prazo (segundos), mesmo que o
/// intervalo escolhido seja maior.
const NOVA_TENTATIVA: i64 = 30 * 60;

/// Só um backup automático por vez neste processo (a tela de dois usuários pode pedir junto).
static UM_POR_VEZ: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub ativo: bool,
    pub intervalo_horas: i64,
    pub pasta: String,
    pub partes: Vec<String>,
    pub manter: u32,
    /// Horário fixo (`HH:MM`). Vazio: qualquer horário, contando o intervalo a partir do último
    /// backup. Com horário, os backups saem nesse horário (e, a cada 6 ou 12 h, nos horários
    /// que vêm depois dele no mesmo ritmo).
    pub horario: String,
    /// Dia do backup semanal com horário fixo: 1 = segunda … 7 = domingo.
    pub dia_semana: u32,
    /// Época em que a regra atual passou a valer (ligado, frequência, horário ou dia mudou). Com
    /// horário fixo, o primeiro backup é o primeiro horário depois disso.
    pub desde: i64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            ativo: false,
            intervalo_horas: 24,
            pasta: String::new(),
            partes: vec![DADOS.into(), NOTAS.into()],
            manter: MANTER_PADRAO,
            horario: String::new(),
            dia_semana: 1,
            desde: 0,
        }
    }
}

/// O resultado da última tentativa que chegou a gravar (ou a falhar gravando).
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Ultimo {
    /// Época (segundos) da última tentativa.
    pub quando: i64,
    pub ok: bool,
    pub arquivo: String,
    pub bytes: u64,
    pub erro: String,
    /// Época do último backup que deu certo: o prazo conta a partir dele.
    pub certo_em: i64,
}

fn erro(msg: impl Into<String>) -> Erro {
    Erro::novo("BackupErro", msg)
}

fn agora() -> i64 {
    chrono::Local::now().timestamp()
}

pub fn config() -> Res<Config> {
    let texto = banco::get_meta(META_CONFIG)?;
    if texto.trim().is_empty() {
        return Ok(Config::default());
    }
    Ok(serde_json::from_str(&texto).unwrap_or_default())
}

fn ultimo() -> Res<Ultimo> {
    let texto = banco::get_meta(META_ULTIMO)?;
    Ok(serde_json::from_str(&texto).unwrap_or_default())
}

/// `HH:MM` → (hora, minuto).
fn hora_minuto(texto: &str) -> Option<(u32, u32)> {
    let (h, m) = texto.trim().split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60 && !texto.trim().ends_with(':')).then_some((h, m))
}

/// O primeiro horário marcado depois de `base` (época), na hora local: `hora` de cada dia e,
/// a cada 6 ou 12 h, os que vêm depois dela no mesmo ritmo; no semanal, só no `dia_semana`.
fn proximo_horario(base: i64, (h, m): (u32, u32), intervalo_horas: i64, dia_semana: u32) -> i64 {
    use chrono::{Datelike, Duration, Local, NaiveTime, TimeZone};
    let Some(base_local) = Local.timestamp_opt(base, 0).earliest() else {
        return base;
    };
    let base_local = base_local.naive_local();
    let hora = NaiveTime::from_hms_opt(h, m, 0).unwrap_or_default();
    // Começa um dia antes, no horário, para pegar também os horários do ritmo de 6/12 h.
    let mut t = (base_local.date() - Duration::days(1)).and_time(hora);
    let passo = if intervalo_horas >= 168 {
        while t.weekday().number_from_monday() != dia_semana.clamp(1, 7) {
            t -= Duration::days(1);
        }
        Duration::days(7)
    } else {
        Duration::hours(intervalo_horas.clamp(1, 24))
    };
    while t <= base_local {
        t += passo;
    }
    Local
        .from_local_datetime(&t)
        .earliest()
        .map_or(base + passo.num_seconds(), |d| d.timestamp())
}

/// (venceu?, época do próximo backup). Sem nenhum backup certo ainda, vence na hora (ou, com
/// horário fixo, no primeiro horário depois de a regra valer).
fn prazo(cfg: &Config, ultimo: &Ultimo, agora: i64) -> (bool, i64) {
    let intervalo = cfg.intervalo_horas.max(1) * 3600;
    let proximo = if !ultimo.ok && ultimo.quando > 0 {
        // A última tentativa falhou (mesmo que no mesmo segundo do último certo): nova
        // tentativa um pouco depois dela.
        ultimo.quando + NOVA_TENTATIVA
    } else if let Some(hm) = hora_minuto(&cfg.horario) {
        proximo_horario(ultimo.certo_em.max(cfg.desde), hm, cfg.intervalo_horas, cfg.dia_semana)
    } else if ultimo.certo_em > 0 {
        ultimo.certo_em + intervalo
    } else {
        0
    };
    (agora >= proximo, proximo)
}

/// A configuração, a última tentativa e quando vence o próximo, para a tela.
pub fn situacao() -> Res<Value> {
    let cfg = config()?;
    let u = ultimo()?;
    let (vencido, proximo) = prazo(&cfg, &u, agora());
    Ok(json!({
        "config": cfg,
        "ultimo": u,
        "vencido": cfg.ativo && !cfg.pasta.trim().is_empty() && vencido,
        "proximo": proximo,
        "intervalos": INTERVALOS_HORAS,
        "agora": agora(),
    }))
}

fn pasta_dos_bancos() -> PathBuf {
    caminhos::normalizar(&banco::caminho_db())
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// Confere e grava a configuração. A pasta precisa aceitar gravação (com a identidade de quem
/// usa o programa) e não pode ser a dos bancos nem ficar dentro dela.
pub fn salvar(mut cfg: Config) -> Res<Value> {
    if !INTERVALOS_HORAS.contains(&cfg.intervalo_horas) {
        return Err(erro("Escolha de quanto em quanto tempo o backup é feito."));
    }
    cfg.partes.retain(|p| p == DADOS || p == NOTAS);
    cfg.partes.sort();
    cfg.partes.dedup();
    if cfg.partes.is_empty() {
        return Err(erro("Escolha o que entra no backup: os dados, as notas ou os dois."));
    }
    cfg.manter = cfg.manter.clamp(1, MANTER_MAX);
    cfg.horario = match cfg.horario.trim() {
        "" => String::new(),
        h => {
            let Some((h, m)) = hora_minuto(h) else {
                return Err(erro("Digite o horário do backup como 00:00 a 23:59."));
            };
            format!("{h:02}:{m:02}")
        }
    };
    if !(1..=7).contains(&cfg.dia_semana) {
        cfg.dia_semana = 1;
    }
    cfg.pasta = cfg.pasta.trim().to_string();
    if cfg.ativo && cfg.pasta.is_empty() {
        return Err(erro("Escolha a pasta onde os backups automáticos são gravados."));
    }
    if !cfg.pasta.is_empty() {
        // Confere o que foi digitado: normalizar completaria um caminho relativo com a pasta
        // atual do processo (no serviço, a pasta do sistema).
        if !Path::new(&cfg.pasta).is_absolute() {
            return Err(erro("Escolha uma pasta com o caminho completo (ex.: D:\\Backups\\Baiacu)."));
        }
        let pasta = caminhos::normalizar(Path::new(&cfg.pasta));
        let bancos = pasta_dos_bancos().to_string_lossy().to_lowercase();
        let escolhida = pasta.to_string_lossy().to_lowercase();
        if !bancos.is_empty()
            && (escolhida == bancos || escolhida.starts_with(&format!("{bancos}{}", std::path::MAIN_SEPARATOR)))
        {
            return Err(erro(
                "Escolha outra pasta: o backup não deve ficar junto dos bancos que ele guarda.",
            ));
        }
        conferir_gravacao(&pasta)?;
        cfg.pasta = pasta.to_string_lossy().into_owned();
    }
    let antes = config()?;
    // A regra do prazo mudou: o horário fixo passa a contar de agora.
    let regra_mudou = antes.ativo != cfg.ativo
        || antes.intervalo_horas != cfg.intervalo_horas
        || antes.horario != cfg.horario
        || antes.dia_semana != cfg.dia_semana;
    cfg.desde = if regra_mudou { agora() } else { antes.desde };
    banco::set_meta(META_CONFIG, &serde_json::to_string(&cfg)?)?;
    if antes != cfg {
        let horario = match (cfg.horario.is_empty(), cfg.intervalo_horas >= 168) {
            (true, _) => String::new(),
            (false, true) => format!(", dia {} às {}", cfg.dia_semana, cfg.horario),
            (false, false) => format!(", às {}", cfg.horario),
        };
        registro::info(
            "backup",
            &format!(
                "Backup automático {}: a cada {} h{horario}, {}, mantém {}, pasta {}.",
                if cfg.ativo { "ligado" } else { "desligado" },
                cfg.intervalo_horas,
                cfg.partes.join("+"),
                cfg.manter,
                if cfg.pasta.is_empty() { "—" } else { &cfg.pasta }
            ),
        );
    }
    situacao()
}

/// Cria a pasta, se preciso, e grava e apaga um arquivo de teste nela.
fn conferir_gravacao(pasta: &Path) -> Res<()> {
    let teste = pasta.join(format!(".baiacu-teste-{}.tmp", std::process::id()));
    let r = caminhos::arquivo_usuario(|| {
        std::fs::create_dir_all(pasta)?;
        std::fs::write(&teste, b"baiacu")?;
        std::fs::remove_file(&teste)
    });
    r.map_err(|e: std::io::Error| {
        erro(format!("Não foi possível gravar na pasta escolhida ({}). Escolha outra pasta.", e.kind()))
    })
}

fn nome_do_arquivo(partes: &[String], quando: chrono::DateTime<chrono::Local>) -> String {
    let mut partes: Vec<&str> = [DADOS, NOTAS]
        .into_iter()
        .filter(|p| partes.iter().any(|x| x == p))
        .collect();
    if partes.is_empty() {
        partes.push(DADOS);
    }
    format!("{PREFIXO}{}_{}.zip", partes.join("_"), quando.format("%Y%m%d_%H%M%S"))
}

/// A data e a hora (`AAAAMMDD_HHMMSS`) de um arquivo do backup automático; `None` para qualquer
/// outro arquivo (que nunca é apagado).
fn carimbo(nome: &str) -> Option<&str> {
    let meio = nome.strip_prefix(PREFIXO)?.strip_suffix(".zip")?;
    let corte = meio.len().checked_sub(16)?;
    let (partes, resto) = meio.split_at(corte);
    let carimbo = resto.strip_prefix('_')?;
    let b = carimbo.as_bytes();
    let formato = b.len() == 15
        && b[8] == b'_'
        && b.iter().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit());
    (formato && matches!(partes, "dados" | "notas" | "dados_notas")).then_some(carimbo)
}

/// Apaga da pasta os backups automáticos além dos `manter` mais recentes. Devolve quantos saíram.
fn podar(pasta: &Path, manter: u32) -> usize {
    let lidos = caminhos::arquivo_usuario(|| {
        let mut nomes = Vec::new();
        for item in std::fs::read_dir(pasta)? {
            let item = item?;
            if item.file_type()?.is_file() {
                nomes.push(item.file_name().to_string_lossy().into_owned());
            }
        }
        Ok::<_, std::io::Error>(nomes)
    });
    let Ok(nomes) = lidos else {
        return 0;
    };
    let mut nossos: Vec<(&str, &String)> = nomes
        .iter()
        .filter_map(|n| carimbo(n).map(|c| (c, n)))
        .collect();
    nossos.sort_unstable_by(|a, b| b.0.cmp(a.0).then_with(|| b.1.cmp(a.1)));
    let mut removidos = 0;
    for (_, nome) in nossos.into_iter().skip(manter.max(1) as usize) {
        match caminhos::arquivo_usuario(|| std::fs::remove_file(pasta.join(nome))) {
            Ok(()) => removidos += 1,
            Err(e) => registro::aviso("backup", &format!("Backup automático antigo não apagado ({nome}): {e}")),
        }
    }
    removidos
}

/// Faz o backup automático se ele venceu (ou na hora, com `agora_mesmo`). Quando não é a hora,
/// devolve `{"feito": false, "motivo": ...}`. Bancos ocupados (`BackupOcupado`) não contam como
/// tentativa: a tela tenta de novo logo.
pub fn executar(agora_mesmo: bool, avisar: &dyn Fn(&Value)) -> Res<Value> {
    let Ok(_vez) = UM_POR_VEZ.try_lock() else {
        return Err(Erro::novo(backup::TIPO_OCUPADO, "Já existe um backup em andamento."));
    };
    backup::verificar_recuperacao()?;
    let cfg = config()?;
    if cfg.pasta.trim().is_empty() {
        return Err(erro("Escolha a pasta onde os backups automáticos são gravados."));
    }
    if !agora_mesmo {
        if !cfg.ativo {
            return Ok(json!({ "feito": false, "motivo": "desligado" }));
        }
        let (vencido, proximo) = prazo(&cfg, &ultimo()?, agora());
        if !vencido {
            return Ok(json!({ "feito": false, "motivo": "no_prazo", "proximo": proximo }));
        }
    }
    let pasta = PathBuf::from(&cfg.pasta);
    let destino = pasta.join(nome_do_arquivo(&cfg.partes, chrono::Local::now()));
    let resultado = backup::fazer_acompanhando(&destino.to_string_lossy(), &cfg.partes, avisar);
    let quando = agora();
    let anterior = ultimo()?;
    match resultado {
        Err(e) if e.tipo == backup::TIPO_OCUPADO || e.tipo == "BancoTrancado" => Err(e),
        Err(e) => {
            registro::erro("backup", &format!("Backup automático falhou: {}", e.msg));
            let u = Ultimo { quando, ok: false, erro: e.msg.clone(), ..anterior };
            banco::set_meta(META_ULTIMO, &serde_json::to_string(&u)?)?;
            Err(e)
        }
        Ok(mut feito) => {
            let u = Ultimo {
                quando,
                ok: true,
                arquivo: feito["arquivo"].as_str().unwrap_or_default().to_string(),
                bytes: feito["bytes"].as_u64().unwrap_or(0),
                erro: String::new(),
                certo_em: quando,
            };
            banco::set_meta(META_ULTIMO, &serde_json::to_string(&u)?)?;
            let removidos = podar(&pasta, cfg.manter);
            if removidos > 0 {
                registro::info("backup", &format!("Backups automáticos antigos apagados: {removidos}."));
            }
            feito["feito"] = json!(true);
            feito["removidos"] = json!(removidos);
            Ok(feito)
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn carimbo_so_dos_nossos() {
        assert_eq!(carimbo("backup_auto_dados_notas_20261207_153000.zip"), Some("20261207_153000"));
        assert_eq!(carimbo("backup_auto_dados_20261207_153000.zip"), Some("20261207_153000"));
        assert_eq!(carimbo("backup_auto_notas_20261207_153000.zip"), Some("20261207_153000"));
        assert_eq!(carimbo("backup_dados_notas_20261207_1530.zip"), None);
        assert_eq!(carimbo("backup_auto_outro_20261207_153000.zip"), None);
        assert_eq!(carimbo("backup_auto_dados_2026120_1530000.zip"), None);
        assert_eq!(carimbo("backup_auto_dados_20261207_153000.zip.tmp"), None);
        assert_eq!(carimbo("backup_auto_.zip"), None);
    }

    #[test]
    fn nome_segue_o_formato_que_a_poda_reconhece() {
        let quando = chrono::Local::now();
        for partes in [vec!["dados"], vec!["notas"], vec!["notas", "dados"]] {
            let partes: Vec<String> = partes.into_iter().map(String::from).collect();
            assert!(carimbo(&nome_do_arquivo(&partes, quando)).is_some());
        }
    }

    #[test]
    fn prazo_conta_do_ultimo_certo_e_tenta_de_novo_depois_de_falha() {
        let cfg = Config { ativo: true, intervalo_horas: 24, pasta: "D:\\b".into(), ..Config::default() };
        // Nunca feito: vence na hora.
        assert!(prazo(&cfg, &Ultimo::default(), 1_000).0);
        // Feito há 1 h: só vence 24 h depois do certo.
        let certo = Ultimo { quando: 10_000, ok: true, certo_em: 10_000, ..Ultimo::default() };
        assert_eq!(prazo(&cfg, &certo, 13_600), (false, 10_000 + 86_400));
        assert!(prazo(&cfg, &certo, 10_000 + 86_400).0);
        // Falhou depois do certo: tenta de novo 30 min depois da falha.
        let falhou = Ultimo { quando: 100_000, ok: false, certo_em: 10_000, ..Ultimo::default() };
        assert_eq!(prazo(&cfg, &falhou, 100_100), (false, 100_000 + NOVA_TENTATIVA));
        assert!(prazo(&cfg, &falhou, 100_000 + NOVA_TENTATIVA).0);
        // Falhou sem nunca ter dado certo: também 30 min.
        let nunca = Ultimo { quando: 5_000, ok: false, ..Ultimo::default() };
        assert_eq!(prazo(&cfg, &nunca, 5_100), (false, 5_000 + NOVA_TENTATIVA));
        // Com outro intervalo, a nova tentativa depois da falha é a mesma.
        let seis = Config { intervalo_horas: 6, ..cfg.clone() };
        assert_eq!(prazo(&seis, &falhou, 100_100).1, 100_000 + NOVA_TENTATIVA);
        // Falhou no mesmo segundo do último certo: também tenta de novo em 30 min.
        let colado = Ultimo { quando: 10_000, ok: false, certo_em: 10_000, ..Ultimo::default() };
        assert_eq!(prazo(&cfg, &colado, 10_100), (false, 10_000 + NOVA_TENTATIVA));
        // Deu certo depois da falha: volta o intervalo normal.
        let voltou = Ultimo { quando: 200_000, ok: true, certo_em: 200_000, ..Ultimo::default() };
        assert_eq!(prazo(&seis, &voltou, 200_100), (false, 200_000 + 6 * 3600));
    }

    fn epoca(texto: &str) -> i64 {
        use chrono::TimeZone;
        let t = chrono::NaiveDateTime::parse_from_str(texto, "%Y-%m-%d %H:%M").unwrap();
        chrono::Local.from_local_datetime(&t).earliest().unwrap().timestamp()
    }

    #[test]
    fn horario_fixo_marca_o_proximo_horario() {
        assert_eq!(hora_minuto("08:30"), Some((8, 30)));
        assert_eq!(hora_minuto("8:05"), Some((8, 5)));
        assert_eq!(hora_minuto("24:00"), None);
        assert_eq!(hora_minuto("12:60"), None);
        assert_eq!(hora_minuto("12"), None);
        // Todo dia às 12:30: antes do horário, é hoje; depois, amanhã.
        assert_eq!(proximo_horario(epoca("2026-12-07 10:00"), (12, 30), 24, 1), epoca("2026-12-07 12:30"));
        assert_eq!(proximo_horario(epoca("2026-12-07 12:30"), (12, 30), 24, 1), epoca("2026-12-08 12:30"));
        // A cada 6 h a partir das 08:00: 08, 14, 20 e 02 h.
        assert_eq!(proximo_horario(epoca("2026-12-07 15:00"), (8, 0), 6, 1), epoca("2026-12-07 20:00"));
        assert_eq!(proximo_horario(epoca("2026-12-07 21:00"), (8, 0), 6, 1), epoca("2026-12-08 02:00"));
        assert_eq!(proximo_horario(epoca("2026-12-07 01:00"), (8, 0), 6, 1), epoca("2026-12-07 02:00"));
        // A cada 12 h a partir das 23:00: 11 h e 23 h.
        assert_eq!(proximo_horario(epoca("2026-12-07 12:00"), (23, 0), 12, 1), epoca("2026-12-07 23:00"));
        // Toda sexta (5) às 18:00; 07/12/2026 é uma segunda.
        assert_eq!(proximo_horario(epoca("2026-12-07 09:00"), (18, 0), 168, 5), epoca("2026-12-11 18:00"));
        assert_eq!(proximo_horario(epoca("2026-12-11 18:00"), (18, 0), 168, 5), epoca("2026-12-18 18:00"));
        assert_eq!(proximo_horario(epoca("2026-12-11 17:00"), (18, 0), 168, 5), epoca("2026-12-11 18:00"));

        // No prazo: conta do último certo ou de quando a regra passou a valer.
        let cfg = Config {
            ativo: true,
            pasta: "D:\\b".into(),
            horario: "12:30".into(),
            desde: epoca("2026-12-07 09:00"),
            ..Config::default()
        };
        let nunca = Ultimo::default();
        assert_eq!(prazo(&cfg, &nunca, epoca("2026-12-07 10:00")), (false, epoca("2026-12-07 12:30")));
        assert!(prazo(&cfg, &nunca, epoca("2026-12-07 12:30")).0);
        // Programa fechado no horário: vence ao abrir, mesmo dias depois.
        assert!(prazo(&cfg, &nunca, epoca("2026-12-09 08:00")).0);
        let certo = Ultimo { quando: epoca("2026-12-07 12:31"), ok: true, certo_em: epoca("2026-12-07 12:31"), ..Ultimo::default() };
        assert_eq!(prazo(&cfg, &certo, epoca("2026-12-07 15:00")), (false, epoca("2026-12-08 12:30")));
        // Falha continua com a nova tentativa em 30 min.
        let falhou = Ultimo { quando: epoca("2026-12-07 12:31"), ok: false, ..Ultimo::default() };
        assert_eq!(prazo(&cfg, &falhou, epoca("2026-12-07 12:40")).1, epoca("2026-12-07 12:31") + NOVA_TENTATIVA);
    }
}
