//! A parte do cadastro que não usa o banco: roda também no Baiacu pelo navegador.
use serde_json::{Value, json};

pub const AMBIENTE_PRODUCAO: &str = "1";
pub const AMBIENTE_HOMOLOGACAO: &str = "2";

pub fn escolher_prestador_inicial(disponiveis: &[String], preferido: &str) -> String {
    if disponiveis.iter().any(|d| d == preferido) {
        preferido.to_string()
    } else {
        disponiveis.first().cloned().unwrap_or_default()
    }
}

/// Tipos de detalhamento de cobrança (tpDetCobranca; planilha oficial AnexoVI v1.04.01 da NT 009).
pub const TIPOS_DE_DETALHE: [(&str, &str); 37] = [
    ("001", "Cond. Comum CRD"),
    ("002", "Cond. Comum M2"),
    ("003", "Cond. Comum Fixo"),
    ("004", "Cond. Comum Fração"),
    ("005", "Cond. Comum Percentual"),
    ("006", "Condomínio CMM"),
    ("007", "Energia Elétrica"),
    ("008", "Água"),
    ("009", "Ar Condicionado"),
    ("010", "Telefone"),
    ("011", "Internet"),
    ("012", "Controle de Pragas"),
    ("013", "Exaustão"),
    ("014", "Gás"),
    ("015", "IPTU"),
    ("016", "Taxa Área"),
    ("017", "Manutenção"),
    ("018", "Multa"),
    ("019", "Seguro"),
    ("020", "Taxa Bombeiro"),
    ("021", "Taxa Administração"),
    ("022", "Taxa Foro"),
    ("023", "Limpeza"),
    ("024", "Taxa de Lixo"),
    ("025", "Tapume"),
    ("026", "Instalação Alarme"),
    ("027", "Segurança"),
    ("028", "Fundo de Promoção e Propaganda"),
    ("029", "Análise de Projeto"),
    ("030", "Fundo de Reserva"),
    ("031", "Laudos e Vistorias"),
    ("032", "Detecção de Fumaça"),
    ("033", "Reanálise de Projeto"),
    ("034", "Taxa Extra"),
    ("035", "Área Vaga"),
    ("036", "Condomínio Irrecuperável"),
    ("999", "Outro"),
];

/// Os tipos de cobrança (tpCobranca), na ordem da planilha.
pub(crate) const TIPOS_DE_COBRANCA: [&str; 6] = ["01", "02", "03", "04", "05", "99"];

/// Os tipos de detalhamento que cada tipo de cobrança admite (mesma planilha); a cobrança
/// "99 - outra" admite todos.
pub fn detalhes_admitidos(tipo_da_cobranca: &str) -> Vec<&'static str> {
    let lista: &[&str] = match tipo_da_cobranca {
        "01" => &[
            "001", "002", "003", "004", "005", "006", "018", "035", "036", "999",
        ],
        "02" => &[
            "007", "008", "009", "010", "011", "012", "013", "014", "017", "018", "019", "023",
            "025", "026", "027", "029", "031", "032", "033", "034", "999",
        ],
        "03" => &["018", "028", "999"],
        "04" => &["015", "016", "020", "021", "022", "024", "999"],
        "05" => &["018", "030", "999"],
        "99" => return TIPOS_DE_DETALHE.iter().map(|(codigo, _)| *codigo).collect(),
        _ => &[],
    };
    lista.to_vec()
}

/// Para a tela montar as listas do detalhamento: os tipos (código, rótulo) e, por tipo de
/// cobrança, os códigos admitidos.
pub fn detalhes_de_cobranca() -> Value {
    let admitidos: serde_json::Map<String, Value> = TIPOS_DE_COBRANCA
        .iter()
        .map(|t| (t.to_string(), json!(detalhes_admitidos(t))))
        .collect();
    json!({
        "tipos": TIPOS_DE_DETALHE.iter().map(|(codigo, nome)| [codigo.to_string(), format!("{codigo} - {nome}")]).collect::<Vec<_>>(),
        "admitidos": admitidos,
    })
}
