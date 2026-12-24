/// Datas da Reforma Tributária que mudam os campos das telas. Espelho de `rust/src/reforma.rs`: o
/// núcleo é quem monta a nota, e a tela só mostra antes o mesmo resultado.
///
/// - PIS e COFINS acabam em 28/02/2027 (LC 214/2025, art. 542, com o adiamento de dois meses
///   homologado no STF em 21/12/2026).
/// - A retenção na fonte das contribuições passa a ser só da CSLL, de 1%, na mesma data (Lei
///   10.833/2003 com a redação do art. 509 da LC 214/2025).
library;

/// Primeira competência sem PIS/COFINS e com a CBS cobrada.
const inicioCbs = '2027-03-01';

/// A [competencia] (AAAA-MM-DD) já é da fase sem PIS/COFINS?
bool semPisCofins(String competencia) =>
    competencia.length >= 10 && competencia.compareTo(inicioCbs) >= 0;

/// O que o tipo de retenção (tpRetPisCofins) soma nas contribuições retidas. Em [fase2027] só a
/// CSLL pode ser retida.
({bool pis, bool cofins, bool csll}) retidasNaFonte(String tipo, {bool fase2027 = false}) {
  final r = switch (tipo) {
    '0' => (pis: false, cofins: false, csll: false),
    '2' || '8' => (pis: false, cofins: false, csll: true),
    '4' => (pis: true, cofins: true, csll: false),
    '5' => (pis: true, cofins: false, csll: false),
    '6' => (pis: false, cofins: true, csll: false),
    '7' => (pis: false, cofins: true, csll: true),
    '9' => (pis: true, cofins: false, csll: true),
    _ => (pis: true, cofins: true, csll: true),
  };
  return fase2027 ? (pis: false, cofins: false, csll: r.csll) : r;
}
