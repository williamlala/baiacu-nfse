/// Campos do serviço que dependem do código de tributação: intermediário, locação de imóvel,
/// condomínio e bens móveis. O MESMO editor aparece na aba Serviço do cadastro do cliente e no
/// "Mais campos do serviço / tributação" do Emitir, que é um espelho do cadastro (regra do
/// usuário, 18/12/2026: o que o cadastro do serviço mostra, o Emitir mostra também).
///
/// Cada unidade do imóvel fica num cartão próprio, com o nome (só para organizar; não vai na
/// nota) e a busca do CEP. Cada parcela fora da base do IBS/CBS é um cartão dentro do da
/// unidade, um tom mais escuro, com o próprio nome no título. "Adicionar unidade" e "Adicionar parcela" ficam fixos
/// acima dos cartões que criam. Uma lista não ganha item novo enquanto houver um em branco, como os
/// contatos do cliente.
library;

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../app/prestador_novo.dart' show BotaoBusca, mascaraDocumento, tiposDocumento;
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';
import '../kit/tabela.dart' show estiloBotaoDaLinha;
import '../tema.dart' show corCartaoInterno;
import 'municipios.dart';
import 'periodo.dart' show abrirVencimento;

/// Limites do XSD 1.02 (o núcleo confere os mesmos).
const maxUnidades = 99;
const maxParcelasPorUnidade = 10;
const maxCobrancas = 20;
const maxDetalhesPorCobranca = 20;
const maxDescontosCondominio = 10;
const maxBensMoveis = 1000;

// ------------------------------------------------------------------------------------------- //
// Opções das listas
// ------------------------------------------------------------------------------------------- //
const tiposDeParcela = [
  Opcao(
    '01',
    '01 - Tributos inclusos no aluguel (IPTU, contribuição de melhoria)',
  ),
  Opcao('02', '02 - Emolumento incluso no aluguel'),
  Opcao('03', '03 - Condomínio incluso no aluguel'),
  Opcao('04', '04 - Redutor social (só locação residencial)'),
  Opcao('99', '99 - Outras parcelas inclusas no aluguel'),
];

const tiposDeCobranca = [
  Opcao('01', '01 - Condomínio ordinário'),
  Opcao('02', '02 - Condomínio privativo'),
  Opcao('03', '03 - Fundo de promoção e propaganda'),
  Opcao('04', '04 - Impostos e taxas'),
  Opcao('05', '05 - Fundo de reserva'),
  Opcao('99', '99 - Outra cobrança'),
];

const tiposDeDescontoCond = [
  Opcao('1', '1 - Incondicionado'),
  Opcao('2', '2 - Condicionado'),
];

String _txt(Map<String, dynamic> m, String k) => (m[k] as String?) ?? '';

/// O valor guardado ("200.00") como o campo mostra ("R$ 200,00").
String _reais(Map<String, dynamic> m) => brlOuVazio(decimalBrl(_txt(m, 'valor')));

/// O valor do campo ("R$ 1.234,56") como vai para o núcleo ("1234,56"); em branco, vazio.
String _semReais(TextEditingController c) => brlDecimal(c.text).replaceAll('.', ',');

/// Soma de campos em reais ("R$ 1.234,56"), em texto decimal ("1234.56").
String somaDe(Iterable<String> valores) {
  final centavos = valores.fold(0, (t, v) => t + (int.tryParse(soDigitos(v)) ?? 0));
  return (centavos / 100).toStringAsFixed(2);
}

Map<String, dynamic>? _tabelaDeDetalhes;

/// Os tipos de detalhe que um tipo de cobrança admite (sem tipo escolhido, todos). A tabela é a
/// do núcleo (é ele quem confere), lida uma vez.
List<Opcao> detalhesDe(String? tipoDaCobranca) {
  final tabela = _tabelaDeDetalhes ??= jaMapa('cadastro.detalhes_de_cobranca');
  final admitidos =
      ((tabela['admitidos'] as Map)[tipoDaCobranca ?? ''] as List?)?.toSet();
  return [
    for (final par in tabela['tipos'] as List)
      if (admitidos == null || admitidos.contains((par as List)[0]))
        Opcao((par as List)[0] as String, par[1] as String),
  ];
}

// ------------------------------------------------------------------------------------------- //
// Itens das listas. Cada item é dono dos seus controles e os solta quando sai da tela.
// ------------------------------------------------------------------------------------------- //
class _Controles {
  final List<VoidCallback> _descartes = [];

  TextEditingController texto([String inicial = '']) {
    final c = TextEditingController(text: inicial);
    _descartes.add(c.dispose);
    return c;
  }

  FocusNode foco() {
    final f = FocusNode();
    _descartes.add(f.dispose);
    return f;
  }

  Suspensa suspensa({String? valor, List<Opcao> opcoes = const []}) {
    final s = Suspensa(valor: valor, opcoes: opcoes);
    s.texto = s.textoDe(s.valor);
    _descartes.add(s.dispose);
    return s;
  }

  /// Descarta depois do quadro que tira os campos da tela (até lá eles ainda os usam).
  void soltar() {
    if (_descartes.isEmpty) return;
    final lista = List<VoidCallback>.of(_descartes);
    _descartes.clear();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      for (final f in lista) {
        try {
          f();
        } catch (_) {}
      }
    });
    WidgetsBinding.instance.scheduleFrame();
  }
}

/// Parcela do aluguel que não entra na base do IBS/CBS (por unidade).
class ParcelaForaDaBase {
  ParcelaForaDaBase(Map<String, dynamic> m) {
    nome = _c.texto(_txt(m, 'nome'));
    tipo = _c.suspensa(
      valor: _txt(m, 'tipo').isEmpty ? null : _txt(m, 'tipo'),
      opcoes: tiposDeParcela,
    );
    descricao = _c.texto(_txt(m, 'descricao'));
    valor = _c.texto(_reais(m));
  }
  final _c = _Controles();

  /// Nome dado pela pessoa ("IPTU", "Água"): o título do cartão; vazio = "Parcela N". Muda só
  /// pela janela do lápis e não vai na nota.
  late final TextEditingController nome;
  late final Suspensa tipo;
  late final TextEditingController descricao;
  late final TextEditingController valor;
  late final focoDescricao = _c.foco();
  late final focoValor = _c.foco();

  String rotulo(int indice) {
    final n = nome.text.trim();
    return n.isEmpty ? 'Parcela ${indice + 1}' : n;
  }

  bool get vazia =>
      nome.text.trim().isEmpty &&
      tipo.valor == null &&
      (tipo.texto ?? '').trim().isEmpty &&
      descricao.text.trim().isEmpty &&
      valor.text.trim().isEmpty;

  Map<String, dynamic> mapa() => {
    'nome': nome.text.trim(),
    'tipo': tipo.valor ?? '',
    'descricao': tipo.valor == '99' ? descricao.text.trim() : '',
    'valor': _semReais(valor),
  };

  void soltar() => _c.soltar();
}

/// O que falta numa parcela fora da base: onde está, o primeiro campo a preencher ("tipo",
/// "descricao" ou "valor") e o aviso.
typedef ParcelaIncompleta = ({int unidade, int parcela, String campo, String aviso});

/// As parcelas fora da base que não podem ser salvas, no mapa de um serviço: sem tipo, sem valor
/// ou, no tipo 99, sem descrição. O redutor social (04) pode ficar sem valor. É a mesma regra do
/// núcleo (`ServicoForm::problemas_das_parcelas`), aqui só para levar a pessoa até o campo.
List<ParcelaIncompleta> parcelasIncompletas(Map<String, dynamic> f) {
  if (!_txt(f, 'cTribNac').startsWith('9903')) return const [];
  final saida = <ParcelaIncompleta>[];
  for (final (i, u) in ((f['loc_unidades'] as List?) ?? const []).indexed) {
    final unidade = Map<String, dynamic>.from(u as Map);
    final apelido = _txt(unidade, 'nome').trim();
    for (final (j, x) in ((unidade['ajustes'] as List?) ?? const []).indexed) {
      final parcela = Map<String, dynamic>.from(x as Map);
      final tipo = _txt(parcela, 'tipo');
      final semValor = (int.tryParse(soDigitos(_txt(parcela, 'valor'))) ?? 0) <= 0;
      final automatica = tipo == '04' && _txt(parcela, 'valor').trim().isEmpty;
      final faltas = [
        if (!tiposDeParcela.any((o) => o.chave == tipo)) ('tipo', 'escolha o tipo'),
        if (tipo == '99' && _txt(parcela, 'descricao').trim().isEmpty)
          ('descricao', 'descreva a parcela'),
        if (semValor && !automatica) ('valor', 'informe o valor'),
      ];
      if (faltas.isEmpty) continue;
      final nome = _txt(parcela, 'nome').trim();
      saida.add((
        unidade: i,
        parcela: j,
        campo: faltas.first.$1,
        aviso:
            '${nome.isEmpty ? 'Parcela ${j + 1}' : nome}, em '
            '${apelido.isEmpty ? 'Unidade ${i + 1}' : apelido}: '
            '${faltas.map((x) => x.$2).join(' e ')}.',
      ));
    }
  }
  return saida;
}

/// Unidade imobiliária da locação ou do condomínio: código CIB OU endereço.
class UnidadeImovel {
  UnidadeImovel(Map<String, dynamic> m) {
    nome = _txt(m, 'nome').trim();
    insc = _c.texto(_txt(m, 'inscImobFisc'));
    cib = _c.texto(_txt(m, 'cCIB'));
    cep = _c.texto(_txt(m, 'CEP'));
    lgr = _c.texto(_txt(m, 'xLgr'));
    nro = _c.texto(_txt(m, 'nro'));
    cpl = _c.texto(_txt(m, 'xCpl'));
    bairro = _c.texto(_txt(m, 'xBairro'));
    for (final a in (m['ajustes'] as List?) ?? const []) {
      parcelas.add(ParcelaForaDaBase(Map<String, dynamic>.from(a as Map)));
    }
  }
  final _c = _Controles();

  /// Nome dado pela pessoa ("Apto 101"); vazio = "Unidade N". Não vai na nota.
  String nome = '';
  late final TextEditingController insc;
  late final TextEditingController cib;
  late final TextEditingController cep;
  late final TextEditingController lgr;
  late final TextEditingController nro;
  late final TextEditingController cpl;
  late final TextEditingController bairro;
  final parcelas = <ParcelaForaDaBase>[];

  String rotulo(int indice) => nome.isEmpty ? 'Unidade ${indice + 1}' : nome;

  /// Nada preenchido: nem identificação, nem endereço, nem parcela com dado.
  bool get vazia =>
      [insc, cib, cep, lgr, nro, cpl, bairro].every((c) => c.text.trim().isEmpty) &&
      parcelas.every((p) => p.vazia);

  Map<String, dynamic> mapa() => {
    'nome': nome,
    'inscImobFisc': insc.text.trim(),
    'cCIB': cib.text.trim(),
    'CEP': cep.text.trim(),
    'xLgr': lgr.text.trim(),
    'nro': nro.text.trim(),
    'xCpl': cpl.text.trim(),
    'xBairro': bairro.text.trim(),
    'ajustes': [for (final p in parcelas) p.mapa()],
  };

  void soltar() {
    for (final p in parcelas) {
      p.soltar();
    }
    _c.soltar();
  }
}

/// Item do detalhamento (opcional) de uma cobrança do condomínio.
class DetalheCobranca {
  DetalheCobranca(Map<String, dynamic> m, String? tipoDaCobranca) {
    tipo = _c.suspensa(
      valor: _txt(m, 'tipo').isEmpty ? null : _txt(m, 'tipo'),
      opcoes: detalhesDe(tipoDaCobranca),
    );
    descricao = _c.texto(_txt(m, 'descricao'));
    valor = _c.texto(_reais(m));
  }
  final _c = _Controles();
  late final Suspensa tipo;
  late final TextEditingController descricao;
  late final TextEditingController valor;

  bool get vazio =>
      tipo.valor == null &&
      (tipo.texto ?? '').trim().isEmpty &&
      descricao.text.trim().isEmpty &&
      valor.text.trim().isEmpty;

  Map<String, dynamic> mapa() => {
    'tipo': tipo.valor ?? '',
    'descricao': descricao.text.trim(),
    'valor': _semReais(valor),
  };

  void soltar() => _c.soltar();
}

/// Cobrança do condomínio, com o seu detalhamento.
class CobrancaCondominio {
  CobrancaCondominio(Map<String, dynamic> m) {
    tipo = _c.suspensa(
      valor: _txt(m, 'tipo').isEmpty ? null : _txt(m, 'tipo'),
      opcoes: tiposDeCobranca,
    );
    descricao = _c.texto(_txt(m, 'descricao'));
    valor = _c.texto(_reais(m));
    for (final x in (m['detalhes'] as List?) ?? const []) {
      detalhes.add(
        DetalheCobranca(Map<String, dynamic>.from(x as Map), _txt(m, 'tipo')),
      );
    }
  }
  final _c = _Controles();
  late final Suspensa tipo;
  late final TextEditingController descricao;
  late final TextEditingController valor;
  final detalhes = <DetalheCobranca>[];

  bool get vazia =>
      tipo.valor == null &&
      (tipo.texto ?? '').trim().isEmpty &&
      descricao.text.trim().isEmpty &&
      valor.text.trim().isEmpty &&
      detalhes.every((x) => x.vazio);

  /// Com detalhamento, o valor da cobrança é a soma dos itens.
  void somar() {
    if (detalhes.isNotEmpty) {
      valor.text = brlOuVazio(decimalBrl(somaDe(detalhes.map((x) => x.valor.text))));
    }
  }

  /// O tipo da cobrança mudou: as listas dos itens passam a oferecer só o que ele admite.
  void acertarDetalhes() {
    final opcoes = detalhesDe(tipo.valor);
    for (final x in detalhes) {
      x.tipo.opcoes = opcoes;
      if (!opcoes.any((o) => o.chave == x.tipo.valor)) x.tipo.por(null);
      x.tipo.avisar();
    }
  }

  Map<String, dynamic> mapa() => {
    'tipo': tipo.valor ?? '',
    'descricao': descricao.text.trim(),
    'valor': _semReais(valor),
    'detalhes': [for (final x in detalhes) x.mapa()],
  };

  void soltar() {
    for (final x in detalhes) {
      x.soltar();
    }
    _c.soltar();
  }
}

/// Desconto do condomínio (incondicionado ou condicionado), com descrição.
class DescontoCondominio {
  DescontoCondominio(Map<String, dynamic> m) {
    tipo = _c.suspensa(
      valor: _txt(m, 'tipo').isEmpty ? null : _txt(m, 'tipo'),
      opcoes: tiposDeDescontoCond,
    );
    descricao = _c.texto(_txt(m, 'descricao'));
    valor = _c.texto(_reais(m));
  }
  final _c = _Controles();
  late final Suspensa tipo;
  late final TextEditingController descricao;
  late final TextEditingController valor;

  bool get vazio =>
      tipo.valor == null &&
      (tipo.texto ?? '').trim().isEmpty &&
      descricao.text.trim().isEmpty &&
      valor.text.trim().isEmpty;

  Map<String, dynamic> mapa() => {
    'tipo': tipo.valor ?? '',
    'descricao': descricao.text.trim(),
    'valor': _semReais(valor),
  };

  void soltar() => _c.soltar();
}

/// Bem móvel locado.
class BemLocado {
  BemLocado(Map<String, dynamic> m) {
    ncm = _c.texto(_txt(m, 'ncm'));
    descricao = _c.texto(_txt(m, 'descricao'));
    quantidade = _c.texto(_txt(m, 'quantidade'));
  }
  final _c = _Controles();
  late final TextEditingController ncm;
  late final TextEditingController descricao;
  late final TextEditingController quantidade;

  bool get vazio =>
      ncm.text.trim().isEmpty &&
      descricao.text.trim().isEmpty &&
      quantidade.text.trim().isEmpty;

  Map<String, dynamic> mapa() => {
    'ncm': ncm.text.trim(),
    'descricao': descricao.text.trim(),
    'quantidade': quantidade.text.trim(),
  };

  void soltar() => _c.soltar();
}

// ------------------------------------------------------------------------------------------- //
// O editor
// ------------------------------------------------------------------------------------------- //
class ExtrasServico {
  ExtrasServico({
    required this.app,
    required this.redesenhar,
    required this.onde,
    this.compacto = false,
    this.aoMudarMunicipio,
  });

  final App app;

  /// Redesenha a tela dona (a janela do cadastro ou o Emitir).
  final VoidCallback redesenhar;

  /// Onde o editor está, para o log: "cadastro do serviço" ou "Emitir".
  final String onde;

  /// Campos densos e de letra menor, como os do "Mais campos" do Emitir.
  final bool compacto;

  /// O município do imóvel mudou: o Local de prestação acompanha.
  final ValueChanged<String>? aoMudarMunicipio;

  final _c = _Controles();
  bool _descartado = false;

  // ---- intermediário ------------------------------------------------------------------- //
  var temIntermediario = false;
  late final ddIntermTipo = _c.suspensa(valor: 'CNPJ', opcoes: tiposDocumento);
  late final fIntermDoc = _c.texto();
  late final fIntermNome = _c.texto();
  late final fIntermIm = _c.texto();

  // ---- imóvel (locação 99.03 e condomínio 99.05) --------------------------------------- //
  late final fLocMun = _c.texto();
  late final fLocCoprop = _c.texto();
  late final fLocVenc = _c.texto();
  late final fCondVenc = _c.texto();
  var vencAutomatico = false;
  var vencDia = 10;
  var vencMeses = 1;
  var vencManualLoc = '';
  var vencManualCond = '';
  final unidades = <UnidadeImovel>[];

  /// Só no Emitir: o redutor social do mês e o que ainda cabe em cada unidade
  /// (`redutor.disponivel`, na ordem das unidades). Nulo: não consultado.
  Map<String, dynamic>? redutor;

  /// Alguma unidade tem a parcela 04 (redutor social).
  bool get temRedutor => unidades.any((u) => u.parcelas.any((p) => p.tipo.valor == '04'));

  /// Como o núcleo reconhece cada unidade de uma nota para outra (CIB, inscrição ou endereço).
  List<Map<String, String>> imoveisDoRedutor() => [
    for (final u in unidades)
      {
        'cCIB': u.cib.text.trim(),
        'inscImobFisc': u.insc.text.trim(),
        'CEP': u.cep.text.trim(),
        'nro': u.nro.text.trim(),
        'xCpl': u.cpl.text.trim(),
      },
  ];

  /// "Redutor social de 12/2026: R\$ 650,74 por mês. Já usado neste imóvel: …" (Emitir).
  String? _textoDoRedutor(int i) {
    final r = redutor;
    final lista = (r?['imoveis'] as List?) ?? const [];
    if (r == null || i >= lista.length) return null;
    final u = Map<String, dynamic>.from(lista[i] as Map);
    String mes(Object? m) {
      final t = '${m ?? ''}';
      return t.length >= 7 ? '${t.substring(5, 7)}/${t.substring(0, 4)}' : t;
    }
    String real(Object? v) => decimalBrl('${v ?? '0'}'); // já com "R\$"
    final provisorio = r['provisorio'] == true ? ' (provisório)' : '';
    final notas = (u['notas'] as num?)?.toInt() ?? 0;
    final usado = notas == 0
        ? 'nenhuma nota do aluguel de ${mes(r['mes_aluguel'])} usou o redutor deste imóvel'
        : 'já usado ${real(u['usado'])} em $notas ${notas == 1 ? 'nota' : 'notas'} do aluguel de '
              '${mes(r['mes_aluguel'])}';
    return 'Redutor social de ${mes(r['mes'])}: ${real(r['valor_mes'])} por mês$provisorio; '
        '$usado. Cabe nesta nota: ${real(u['disponivel'])}. Com o valor em branco, o Baiacu '
        'calcula na emissão.';
  }

  // ---- condomínio e bens móveis -------------------------------------------------------- //
  final cobrancas = <CobrancaCondominio>[];
  final descontosCond = <DescontoCondominio>[];
  final bens = <BemLocado>[];

  // ---- carregar e gravar ----------------------------------------------------------------- //
  /// Preenche tudo a partir de um serviço (mapa do núcleo). Mapa vazio = sem serviço.
  void carregar(Map<String, dynamic> sf) {
    String s(String k) => (sf[k] as String?) ?? '';
    temIntermediario = [
      s('interm_documento'),
      s('interm_xNome'),
      s('interm_IM'),
    ].any((v) => v.trim().isNotEmpty);
    ddIntermTipo.por(s('interm_tipo').isEmpty ? 'CNPJ' : s('interm_tipo'));
    // Sem documento, nada a mascarar: o Emitir abre sem serviço e não chama o núcleo à toa.
    final docInterm = s('interm_documento');
    fIntermDoc.text = docInterm.isEmpty ? '' : mascaraDocumento(docInterm, ddIntermTipo.valor);
    fIntermNome.text = s('interm_xNome');
    fIntermIm.text = s('interm_IM');
    ddIntermTipo.avisar();
    fLocMun.text = s('loc_cMun');
    fLocCoprop.text = copropriedadeVirgula(
      s('loc_pCopropriedade').replaceAll('.', ','),
    );
    vencAutomatico = sf['venc_automatico'] == true;
    vencDia = (sf['venc_dia'] as num?)?.toInt() ?? 10;
    vencMeses = (sf['venc_meses'] as num?)?.toInt() ?? 1;
    vencManualLoc = s('loc_dVencOrig');
    vencManualCond = s('cond_dVencOrig');
    _trocar(unidades, [
      for (final u in (sf['loc_unidades'] as List?) ?? const [])
        UnidadeImovel(Map<String, dynamic>.from(u as Map)),
    ], (u) => u.soltar());
    _trocar(bens, [
      for (final x in (sf['bens_moveis'] as List?) ?? const [])
        BemLocado(Map<String, dynamic>.from(x as Map)),
    ], (x) => x.soltar());
    _trocar(cobrancas, [
      for (final x in (sf['cond_cobrancas'] as List?) ?? const [])
        CobrancaCondominio(Map<String, dynamic>.from(x as Map)),
    ], (x) => x.soltar());
    _trocar(descontosCond, [
      for (final x in (sf['cond_descontos'] as List?) ?? const [])
        DescontoCondominio(Map<String, dynamic>.from(x as Map)),
    ], (x) => x.soltar());
    atualizarVencimentoVisual();
  }

  /// Troca os itens. Os de antes ainda podem estar na tela e só são soltos em [telaRedesenhada].
  void _trocar<T>(List<T> lista, List<T> novos, void Function(T) soltar) {
    for (final x in lista) {
      _aSoltar.add(() => soltar(x));
    }
    lista
      ..clear()
      ..addAll(novos);
  }

  /// Itens que saíram das listas, à espera do redesenho que tira os campos deles da tela.
  final List<VoidCallback> _aSoltar = [];

  /// A tela dona chama no começo do `build`. O Emitir escondido recarrega o serviço (o cliente foi
  /// salvo em Clientes) e só se redesenha quando volta à vista: soltos antes disso, os campos
  /// antigos continuavam montados com controles descartados.
  void telaRedesenhada() {
    if (_aSoltar.isEmpty) return;
    final lista = List<VoidCallback>.of(_aSoltar);
    _aSoltar.clear();
    for (final soltar in lista) {
      soltar(); // espera o fim deste quadro (ver _Controles.soltar)
    }
  }

  /// Grava no mapa do serviço o que este editor cuida. O núcleo só guarda os dados de locação
  /// quando o código de tributação é de locação (ou de condomínio).
  void gravar(Map<String, dynamic> f) {
    f['interm_tipo'] = ddIntermTipo.valor ?? 'CNPJ';
    f['interm_documento'] = temIntermediario ? soDoc(fIntermDoc.text) : '';
    f['interm_xNome'] = temIntermediario ? fIntermNome.text.trim() : '';
    f['interm_IM'] = temIntermediario ? fIntermIm.text.trim() : '';
    f['loc_cMun'] = fLocMun.text.trim();
    f['loc_pCopropriedade'] = fLocCoprop.text.trim();
    f['loc_dVencOrig'] = vencAutomatico
        ? vencManualLoc
        : dataBrParaIso(fLocVenc.text.trim());
    f['venc_automatico'] = vencAutomatico;
    f['venc_dia'] = vencDia;
    f['venc_meses'] = vencMeses;
    f['loc_unidades'] = [for (final u in unidades) u.mapa()];
    f['bens_moveis'] = [for (final x in bens) x.mapa()];
    f['cond_dVencOrig'] = vencAutomatico
        ? vencManualCond
        : dataBrParaIso(fCondVenc.text.trim());
    f['cond_cobrancas'] = [for (final x in cobrancas) x.mapa()];
    f['cond_descontos'] = [for (final x in descontosCond) x.mapa()];
  }

  /// O vencimento do serviço como está na tela, salvo ou não. O Emitir acompanha por ele o
  /// Vencimento original do cabeçalho (o registro compara por valor: só muda se algo mudou).
  ({bool automatico, int dia, int meses, String locacao, String condominio})
  vencimentoNaTela() => (
    automatico: vencAutomatico,
    dia: vencDia,
    meses: vencMeses,
    locacao: vencAutomatico ? vencManualLoc : dataBrParaIso(fLocVenc.text.trim()),
    condominio: vencAutomatico ? vencManualCond : dataBrParaIso(fCondVenc.text.trim()),
  );

  /// Valor da nota e descontos do condomínio, como o núcleo soma (decimal com ponto; "" = 0).
  ({String servico, String incondicionado, String condicionado}) valoresDoCondominio() {
    String ou(String v) => v == '0.00' ? '' : v;
    String desconto(String tipo) => ou(
      somaDe(descontosCond.where((d) => d.tipo.valor == tipo).map((d) => d.valor.text)),
    );
    return (
      servico: ou(somaDe(cobrancas.map((x) => x.valor.text))),
      incondicionado: desconto('1'),
      condicionado: desconto('2'),
    );
  }

  void descartar() {
    _descartado = true;
    telaRedesenhada();
    for (final u in unidades) {
      u.soltar();
    }
    for (final x in cobrancas) {
      x.soltar();
    }
    for (final x in descontosCond) {
      x.soltar();
    }
    for (final x in bens) {
      x.soltar();
    }
    _c.soltar();
  }

  // ---- vencimento -------------------------------------------------------------------------- //
  String vencimentoAutomaticoIso() => ja<String>('cadastro.calcular_vencimento', {
    'referencia': DateTime.now().toIso8601String().substring(0, 10),
    'dia': vencDia,
    'meses': vencMeses,
  });

  void atualizarVencimentoVisual() {
    if (vencAutomatico) {
      if (vencDia < 1 || vencDia > 31 || vencMeses < 0 || vencMeses > 12) {
        fLocVenc.clear();
        fCondVenc.clear();
        return;
      }
      final visual = dataIsoParaBr(vencimentoAutomaticoIso());
      fLocVenc.text = visual;
      fCondVenc.text = visual;
    } else {
      fLocVenc.text = dataIsoParaBr(vencManualLoc);
      fCondVenc.text = dataIsoParaBr(vencManualCond);
    }
  }

  void configurarVencimento() {
    var ligado = vencAutomatico;
    late final Dialogo config;
    late final Suspensa dia;
    late final Suspensa meses;
    config = Dialogo(
      titulo: (_) => textoTitulo('Configurar vencimento'),
      largura: 460,
      conteudo: (_) => col([
        Marcar(
          valor: ligado,
          rotulo: 'Calcular vencimento automaticamente',
          aoMudar: (v) {
            ligado = v == true;
            config.atualizar();
          },
          idLayout: 'Vencimento.automatico',
        ),
        ListaSuspensa(
          estado: dia,
          rotulo: 'Todo dia',
          largura: 130,
          desabilitado: !ligado,
          idLayout: 'Vencimento.dia',
        ),
        ListaSuspensa(
          estado: meses,
          rotulo: 'Mês de vencimento',
          largura: 400,
          desabilitado: !ligado,
          idLayout: 'Vencimento.meses',
        ),
        const Tx(
          'A referência é o mês da competência do aluguel. Dias que não existirem serão ajustados ao último dia do mês.',
          tam: Letra.apoio,
          idLayout: 'Texto.cliente_form.explicacaoReferencia',
        ),
      ], justa: true, idLayout: 'Vencimento.conteudo'),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(config),
          idLayout: 'ClienteForm.botaoCancelar3',
        ),
        Botao(
          'Salvar',
          icone: Icons.save,
          aoClicar: () {
            if (!vencAutomatico) {
              vencManualLoc = dataBrParaIso(fLocVenc.text);
              vencManualCond = dataBrParaIso(fCondVenc.text);
            }
            vencAutomatico = ligado;
            vencDia = int.tryParse(dia.valor ?? '') ?? 10;
            vencMeses = int.tryParse(meses.valor ?? '') ?? 1;
            atualizarVencimentoVisual();
            registrar(
              'Vencimento do serviço ($onde): '
              '${vencAutomatico ? 'automático, dia $vencDia, $vencMeses mês(es) após a competência' : 'data fixa'}.',
            );
            app.fecharEsta(config);
            redesenhar();
          },
          idLayout: 'ClienteForm.botaoSalvar2',
        ),
      ],
      idLayout: 'Vencimento.configuracao',
    );
    dia = config.suspensa(
      valor: '$vencDia',
      opcoes: [for (var i = 1; i <= 31; i++) Opcao('$i', '$i')],
    );
    meses = config.suspensa(
      valor: '$vencMeses',
      opcoes: [
        const Opcao('0', 'Do mesmo mês da competência'),
        const Opcao('1', 'Do mês subsequente'),
        for (var i = 2; i <= 12; i++) Opcao('$i', '$i meses após a competência'),
      ],
    );
    app.mostrarDialogo(config);
  }

  void escolherVencimento(bool locacao) {
    final campo = locacao ? fLocVenc : fCondVenc;
    abrirVencimento(app, lerDataDoCampo(campo.text) ?? DateTime.now(), (data) {
      if (_descartado) return;
      campo.text = diaBr(data);
      redesenhar();
    });
  }

  // ---- ações das unidades ------------------------------------------------------------------ //
  void adicionarUnidade() {
    if (unidades.any((u) => u.vazia)) {
      app.toast('Preencha a unidade vazia antes de adicionar outra.', erro: true);
      return;
    }
    unidades.add(UnidadeImovel(const {}));
    registrar('Unidade ${unidades.length} adicionada ($onde).');
    redesenhar();
  }

  void adicionarParcela(UnidadeImovel u, int indice) {
    if (u.parcelas.any((p) => p.vazia)) {
      app.toast('Preencha a parcela vazia antes de adicionar outra.', erro: true);
      return;
    }
    u.parcelas.add(ParcelaForaDaBase(const {}));
    registrar('Parcela fora da base adicionada em ${u.rotulo(indice)} ($onde).');
    redesenhar();
  }

  /// Avisa a parcela incompleta e leva até o campo que falta. A tela dona já mostra o serviço.
  void mostrarIncompleta(List<ParcelaIncompleta> faltas) {
    final x = faltas.first;
    final mais = faltas.length - 1;
    app.toast(
      '${x.aviso}${mais == 0 ? '' : ' Há mais $mais ${mais == 1 ? 'parcela incompleta' : 'parcelas incompletas'}.'} '
      'Se ela não existe, exclua pelo lápis.',
      erro: true,
    );
    if (x.unidade >= unidades.length || x.parcela >= unidades[x.unidade].parcelas.length) return;
    final p = unidades[x.unidade].parcelas[x.parcela];
    final foco = switch (x.campo) {
      'valor' => p.focoValor,
      'descricao' => p.focoDescricao,
      _ => p.tipo.foco,
    };
    // Depois do quadro: a aba ou o serviço pode ter acabado de entrar na tela.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final onde = foco.context;
      if (_descartado || onde == null || !onde.mounted) return;
      // Primeiro o meio da tela (com o nome da parcela à vista), depois o foco: ao recebê-lo, o
      // campo só rola o bastante para o cursor aparecer e atropelaria uma rolagem em andamento.
      Scrollable.ensureVisible(onde, alignment: 0.5);
      foco.requestFocus();
    });
    WidgetsBinding.instance.scheduleFrame();
  }

  /// O lápis da parcela: muda o nome ou exclui, como o da unidade.
  void editarParcela(UnidadeImovel u, ParcelaForaDaBase p) {
    final indice = u.parcelas.indexOf(p);
    if (indice < 0) return;
    _janelaDoNome(
      titulo: 'Editar parcela',
      rotulo: 'Nome da parcela',
      nome: p.nome.text.trim(),
      padrao: 'Parcela ${indice + 1}',
      explicacao:
          'O nome só organiza o cadastro (ex.: IPTU, Água, Alvará). Ele não vai na nota. '
          'Em branco, a parcela aparece pelo número.',
      excluir: 'Excluir parcela',
      tamanho: TamanhosServicosTributos.campoNomeDaParcela,
      id: 'Locacao.parcela',
      existe: () => u.parcelas.contains(p),
      aoSalvar: (novo) => p.nome.text = novo,
      aoExcluir: () => excluirParcela(u, p),
    );
  }

  /// Exclui a parcela (a mudança vale ao salvar o serviço). Com dados, pergunta antes.
  void excluirParcela(UnidadeImovel u, ParcelaForaDaBase p) {
    final indice = u.parcelas.indexOf(p);
    if (indice < 0) return;
    final rotulo = p.rotulo(indice);
    void excluir() {
      if (!u.parcelas.remove(p)) return;
      p.soltar();
      registrar('$rotulo excluída de ${u.rotulo(unidades.indexOf(u))} ($onde).');
      redesenhar();
    }

    if (p.vazia) {
      excluir();
      return;
    }
    _confirmarExclusao(
      titulo: 'Excluir parcela',
      pergunta: 'Excluir "$rotulo"? A exclusão vale quando o serviço for salvo.',
      id: 'Locacao.parcela',
      aoExcluir: excluir,
    );
  }

  /// O lápis da unidade: muda o nome ou exclui.
  void editarUnidade(UnidadeImovel u) {
    final indice = unidades.indexOf(u);
    if (indice < 0) return;
    _janelaDoNome(
      titulo: 'Editar unidade',
      rotulo: 'Nome da unidade',
      nome: u.nome,
      padrao: 'Unidade ${indice + 1}',
      explicacao:
          'O nome só organiza o cadastro (ex.: Apto 101, Loja 2). Ele não vai na nota. '
          'Em branco, a unidade aparece pelo número.',
      excluir: 'Excluir unidade',
      tamanho: TamanhosServicosTributos.campoNomeDaUnidade,
      id: 'Locacao.unidade',
      existe: () => unidades.contains(u),
      aoSalvar: (novo) => u.nome = novo,
      aoExcluir: () => excluirUnidade(u),
    );
  }

  /// Exclui a unidade (a mudança vale ao salvar o serviço). Com dados, pergunta antes.
  void excluirUnidade(UnidadeImovel u) {
    final indice = unidades.indexOf(u);
    if (indice < 0) return;
    final rotulo = u.rotulo(indice);
    void excluir() {
      if (!unidades.remove(u)) return;
      u.soltar();
      registrar('$rotulo excluída ($onde).');
      redesenhar();
    }

    if (u.vazia) {
      excluir();
      return;
    }
    _confirmarExclusao(
      titulo: 'Excluir unidade',
      pergunta:
          'Excluir "$rotulo" e as parcelas dela? A exclusão vale quando o serviço for salvo.',
      id: 'Locacao.unidade',
      aoExcluir: excluir,
    );
  }

  /// Janela do lápis de um cartão (unidade ou parcela): o nome, só para organizar, e a exclusão.
  void _janelaDoNome({
    required String titulo,
    required String rotulo,
    required String nome,
    required String padrao,
    required String explicacao,
    required String excluir,
    required Tamanho tamanho,
    required String id,
    required bool Function() existe,
    required ValueChanged<String> aoSalvar,
    required VoidCallback aoExcluir,
  }) {
    late final Dialogo d;
    late final TextEditingController campo;
    void salvar() {
      final novo = campo.text.trim();
      final continua = existe();
      app.fecharEsta(d);
      if (!continua) return;
      if (novo != nome) {
        registrar('$padrao renomeada para "${novo.isEmpty ? padrao : novo}" ($onde).');
      }
      aoSalvar(novo);
      redesenhar();
    }

    d = Dialogo(
      titulo: (_) => app.tituloComX(titulo),
      largura: 400,
      conteudo: (_) => col([
        CampoTexto(
          controle: campo,
          rotulo: rotulo,
          dica: padrao,
          largura: tamanho.largura!,
          altura: tamanho.altura,
          focoInicial: true,
          maximo: 40,
          ocultarContador: true,
          aoEnviar: (_) => salvar(),
          idLayout: tamanho.id,
        ),
        Tx(
          explicacao,
          tam: Letra.apoio,
          cor: Colors.grey.shade600,
          idLayout: '$id.explicacaoNome',
        ),
      ], justa: true, idLayout: '$id.editar.conteudo'),
      acaoEsquerda: (_) => Botao.contorno(
        excluir,
        icone: Icones.excluir,
        cor: Colors.red.shade700,
        aoClicar: () {
          app.fecharEsta(d);
          aoExcluir();
        },
        idLayout: '$id.excluir',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: '$id.cancelar',
        ),
        Botao(
          'Salvar',
          icone: Icons.save,
          aoClicar: salvar,
          idLayout: '$id.salvar',
        ),
      ],
      idLayout: '$id.editar',
    );
    campo = d.texto(nome);
    app.mostrarDialogo(d);
  }

  void _confirmarExclusao({
    required String titulo,
    required String pergunta,
    required String id,
    required VoidCallback aoExcluir,
  }) {
    late final Dialogo d;
    d = Dialogo(
      titulo: (_) => app.tituloComX(titulo),
      largura: 400,
      conteudo: (_) => Tx(pergunta, idLayout: '$id.confirmarExclusao'),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: '$id.exclusao.cancelar',
        ),
        Botao(
          'Excluir',
          icone: Icones.excluir,
          aoClicar: () {
            app.fecharEsta(d);
            aoExcluir();
          },
          idLayout: '$id.exclusao.confirmar',
        ),
      ],
      idLayout: '$id.exclusao',
    );
    app.mostrarDialogo(d);
  }

  /// Busca o endereço do CEP da unidade (mesma consulta do endereço do cliente).
  void buscarCep(UnidadeImovel u) {
    if (!app.temPermissao('clientes.consulta_publica')) {
      app.exigirPermissao('clientes.consulta_publica', () => buscarCep(u));
      return;
    }
    final cep = soDigitos(u.cep.text);
    if (cep.length != 8) {
      app.toast('Informe um CEP (8 dígitos) para buscar.', erro: true);
      return;
    }
    final rotulo = u.rotulo(unidades.indexOf(u));
    app.toast('Consultando CEP...');
    registrar('Consulta do CEP de $rotulo ($onde).');
    app.emSegundoPlano(() async {
      Map dados;
      try {
        dados = await chamar<Map>('consulta.cep', {'cep': cep});
      } catch (e) {
        registrar('Falha ao consultar o CEP de $rotulo: $e', nivel: 'warning');
        app.toast('Falha ao consultar CEP: $e', erro: true);
        return;
      }
      // A unidade saiu, o CEP mudou ou a tela fechou enquanto a consulta andava.
      if (_descartado || !unidades.contains(u) || soDigitos(u.cep.text) != cep) return;
      String t(String k) => (dados[k] as String?) ?? '';
      if (t('xLgr').isNotEmpty) u.lgr.text = t('xLgr').toUpperCase();
      if (t('xBairro').isNotEmpty) u.bairro.text = t('xBairro').toUpperCase();
      final cmun = t('cMun');
      final atual = soDigitos(fLocMun.text);
      if (cmun.isNotEmpty && atual.isEmpty) {
        fLocMun.text = cmun;
        aoMudarMunicipio?.call(cmun);
      }
      redesenhar();
      if (cmun.isNotEmpty && atual.isNotEmpty && atual != cmun) {
        app.toast(
          'Endereço do CEP preenchido, mas o CEP é de outro município (IBGE $cmun). '
          'O município do imóvel informado é $atual: confira.',
          erro: true,
        );
      } else {
        app.toast('Endereço do CEP preenchido.');
      }
    });
  }

  // ---- desenho ------------------------------------------------------------------------------ //
  static const _rotuloCompacto = TextStyle(fontSize: Letra.texto);

  Widget _campo(
    TextEditingController c,
    String rotulo,
    Tamanho tamanho, {
    required bool travado,
    String Function(String)? mascara,
    bool pct = false,
    String? dica,
    String? dicaMouse,
    String? rotuloNaBorda,
    ValueChanged<String>? aoMudar,
    FocusNode? foco,
  }) => CampoTexto(
    controle: c,
    foco: foco,
    rotulo: rotulo,
    rotuloNaBorda: rotuloNaBorda,
    largura: tamanho.largura!,
    altura: tamanho.altura,
    desabilitado: travado,
    dica: dica,
    dicaMouse: dicaMouse,
    tamanhoTexto: compacto ? Letra.campo : null,
    estiloRotulo: compacto ? _rotuloCompacto : null,
    denso: compacto ? true : null,
    textoSufixo: pct ? const Tx('%', idLayout: 'Texto.cliente_form.texto1449') : null,
    mascara: mascara ?? (pct ? pctVirgula : null),
    aoMudar: aoMudar,
    idLayout: tamanho.id,
  );

  Widget _lista(
    Suspensa s,
    String rotulo,
    Tamanho tamanho, {
    required bool travado,
    ValueChanged<String?>? aoSelecionar,
  }) => ListaSuspensa(
    estado: s,
    rotulo: rotulo,
    largura: tamanho.largura!,
    altura: tamanho.altura,
    editavel: true,
    filtrar: true,
    substituirAoFocar: true,
    desabilitado: travado,
    tamanhoTexto: compacto ? Letra.campo : null,
    estiloRotulo: compacto ? _rotuloCompacto : null,
    denso: compacto,
    aoSelecionar: aoSelecionar,
    idLayout: tamanho.id,
  );

  static String Function(String) _ate(int n, {bool maiusculo = false}) => (s) {
    final v = maiusculo ? s.toUpperCase() : s;
    return v.length > n ? v.substring(0, n) : v;
  };

  static String Function(String) _soNumeros(int max) => (s) {
    final dig = soDigitos(s);
    return dig.length > max ? dig.substring(0, max) : dig;
  };

  static String _maiusculas(String s) => s.toUpperCase();

  /// Item de uma lista que se repete: a chave é o próprio item (os grupos de dentro repetem o
  /// mesmo idLayout em cada item e não podem ser irmãos com a mesma chave).
  static Widget _item(Object item, Widget filho) =>
      KeyedSubtree(key: ObjectKey(item), child: filho);

  /// Intermediário (imobiliária, por exemplo): caixa de marcar e, marcada, os dados dele.
  List<Widget> intermediario({required bool travado}) => [
    Marcar(
      valor: temIntermediario,
      rotulo: 'Informar intermediário no Brasil (ex.: imobiliária)',
      desabilitado: travado,
      aoMudar: travado
          ? null
          : (v) {
              temIntermediario = v == true;
              redesenhar();
            },
      idLayout: 'Cliente.intermediario.informar',
    ),
    if (temIntermediario) ...[
      Tx(
        'O cliente continua sendo o tomador do aluguel. Identifique aqui quem intermediou a operação.',
        tam: Letra.apoio,
        cor: Colors.grey.shade600,
        idLayout: 'Cliente.intermediario.orientacao',
      ),
      lin(
        [
          ListaSuspensa(
            estado: ddIntermTipo,
            rotulo: 'Tipo',
            largura: 110,
            desabilitado: travado,
            tamanhoTexto: compacto ? Letra.campo : null,
            estiloRotulo: compacto ? _rotuloCompacto : null,
            denso: compacto,
            aoSelecionar: (_) {
              fIntermDoc.text = mascaraDocumento(fIntermDoc.text, ddIntermTipo.valor);
              redesenhar();
            },
            idLayout: 'Cliente.intermediario.tipo',
          ),
          CampoTexto(
            controle: fIntermDoc,
            rotulo: 'Documento do intermediário',
            largura: 190,
            desabilitado: travado,
            tamanhoTexto: compacto ? Letra.campo : null,
            estiloRotulo: compacto ? _rotuloCompacto : null,
            denso: compacto ? true : null,
            mascara: (v) => mascaraDocumento(v, ddIntermTipo.valor),
            idLayout: 'Cliente.intermediario.documento',
          ),
          CampoTexto(
            controle: fIntermNome,
            rotulo: 'Nome / Razão social do intermediário',
            largura: 400,
            desabilitado: travado,
            maximo: 150,
            ocultarContador: true,
            tamanhoTexto: compacto ? Letra.campo : null,
            estiloRotulo: compacto ? _rotuloCompacto : null,
            denso: compacto ? true : null,
            mascara: _maiusculas,
            idLayout: 'Cliente.intermediario.nome',
          ),
          CampoTexto(
            controle: fIntermIm,
            rotulo: 'Inscrição municipal do intermediário (opcional)',
            largura: 110 + Medida.espacoEntreCampos + 190, // termina com o documento, em cima
            desabilitado: travado,
            maximo: 15,
            ocultarContador: true,
            tamanhoTexto: compacto ? Letra.campo : null,
            estiloRotulo: compacto ? _rotuloCompacto : null,
            denso: compacto ? true : null,
            idLayout: 'Cliente.intermediario.inscricao',
          ),
        ],
        quebra: true,
        idLayout: 'Cliente.intermediario.campos',
      ),
    ],
  ];

  /// Locação de imóvel (`locacao`) ou o imóvel do condomínio: município, copropriedade,
  /// vencimento, "Adicionar unidade" e um cartão por unidade.
  List<Widget> blocoImovel({
    required bool locacao,
    required bool travado,
    required Widget Function(String) titulo,
  }) {
    final t = travado;
    final cinza = Colors.grey.shade600;
    final venc = locacao ? fLocVenc : fCondVenc;
    return [
      divisor(),
      titulo(locacao ? 'Locação de imóvel' : 'Condomínio'),
      Tx(
        locacao
            ? 'O valor total do aluguel sai do valor da nota e do percentual de copropriedade '
                  '(100% quando há um só locador). A copropriedade e o vencimento valem para '
                  'a nota inteira, com todas as unidades.'
            : 'O valor da nota é a soma das cobranças abaixo; os descontos da nota, a soma dos '
                  'descontos abaixo.',
        tam: Letra.apoio,
        cor: cinza,
        largura: TamanhosServicosTributos.rotuloLocacaoLeiauteNovoDaNFSENT009.largura,
        altura: TamanhosServicosTributos.rotuloLocacaoLeiauteNovoDaNFSENT009.altura,
        idLayout: 'TamanhosServicosTributos.rotuloLocacaoLeiauteNovoDaNFSENT009',
      ),
      lin(
        [
          CampoMunicipio(
            codigo: fLocMun,
            rotulo: 'Cód. Muni. do imóvel (cMun)',
            tamanho: TamanhosServicosTributos.campoMunicipioDoImovelIBGE,
            desabilitado: t,
            compacto: compacto,
            aoMudar: (v) => aoMudarMunicipio?.call(v),
          ),
          if (locacao)
            _campo(
              fLocCoprop,
              'Copropriedade',
              TamanhosServicosTributos.campoCopropriedade,
              travado: t,
              pct: true,
              mascara: copropriedadeVirgula,
              dica: '100,00',
              dicaMouse:
                  'Participação do locador: de 0 a 100%, com até duas casas decimais. Um único locador: 100%.',
            ),
          lin(
            [
              CampoTexto(
                controle: venc,
                rotulo: 'Vencimento original',
                largura: TamanhosServicosTributos.campoVencimentoOriginalAAAAMMDD.largura,
                altura: TamanhosServicosTributos.campoVencimentoOriginalAAAAMMDD.altura,
                desabilitado: t || vencAutomatico,
                somenteLeitura: true,
                tamanhoTexto: compacto ? Letra.campo : null,
                estiloRotulo: compacto ? _rotuloCompacto : null,
                denso: compacto ? true : null,
                sufixo: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (venc.text.isNotEmpty && !vencAutomatico)
                      BotaoIcone(
                        Icons.clear,
                        dica: 'Limpar vencimento',
                        desabilitado: t,
                        aoClicar: () {
                          venc.clear();
                          redesenhar();
                        },
                        idLayout: 'ClienteForm.botaoIconeLimparVencimento',
                      ),
                    BotaoIcone(
                      Icones.calendario,
                      dica: 'Escolher no calendário',
                      desabilitado: t || vencAutomatico,
                      aoClicar: () => escolherVencimento(locacao),
                      idLayout: 'ClienteForm.botaoIconeEscolherNoCalendario',
                    ),
                  ],
                ),
                idLayout: 'TamanhosServicosTributos.campoVencimentoOriginalAAAAMMDD',
                dicaMouse: locacao
                    ? (vencAutomatico
                          ? 'Vencimento automático pela competência do aluguel. Esta é uma prévia para o mês atual; a emissão usa a competência efetiva.'
                          : 'Data limite original para pagar este aluguel. Ex.: aluguel de outubro vence em 10/11. Não é o fim do contrato.')
                    : 'Data limite original para pagar esta cobrança do condomínio.',
              ),
              Botao.contorno(
                'Config. venc.',
                largura: 140, // termina com a Copropriedade, em cima
                icone: Icons.settings,
                desabilitado: t,
                aoClicar: configurarVencimento,
                idLayout: 'Vencimento.abrirConfiguracao',
              ),
            ],
            justa: true,
            idLayout: 'Vencimento.campoEConfiguracao',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.cliente_form.lin.7',
      ),
      // Fixo no grupo: não desce conforme as unidades entram.
      Botao.contorno(
        'Adicionar unidade',
        icone: Icones.incluir,
        desabilitado: t || unidades.length >= maxUnidades,
        aoClicar: adicionarUnidade,
        largura: TamanhosServicosTributos.botaoAdicionarUnidade.largura,
        altura: TamanhosServicosTributos.botaoAdicionarUnidade.altura,
        idLayout: 'TamanhosServicosTributos.botaoAdicionarUnidade',
      ),
      for (final (i, u) in unidades.indexed)
        _item(u, _cartaoUnidade(u, i, locacao: locacao, travado: t)),
    ];
  }

  Widget _cartaoUnidade(
    UnidadeImovel u,
    int i, {
    required bool locacao,
    required bool travado,
  }) {
    final t = travado;
    final cinza = Colors.grey.shade600;
    return Builder(
      builder: (context) => Ct(
        borda: Border.all(color: Theme.of(context).colorScheme.outlineVariant),
        raio: BorderRadius.circular(10),
        padding: const EdgeInsets.fromLTRB(12, 6, 12, 12),
        idLayout: 'Locacao.unidade.quadro',
        child: col(
          [
            _cabecalhoDoCartao(
              icone: Icons.home_work_outlined,
              cor: Theme.of(context).colorScheme.primary,
              nome: u.rotulo(i),
              dica: 'Renomear ou excluir a unidade',
              travado: t,
              aoEditar: () => editarUnidade(u),
              id: 'Locacao.unidade',
            ),
            Tx(
              'Identifique a unidade pelo código CIB ou pelo endereço (um dos dois).',
              tam: Letra.apoio,
              cor: cinza,
              largura:
                  TamanhosServicosTributos.rotuloIdentifiqueAUnidadePeloCodigoCIBOuPelo.largura,
              altura:
                  TamanhosServicosTributos.rotuloIdentifiqueAUnidadePeloCodigoCIBOuPelo.altura,
              idLayout: 'TamanhosServicosTributos.rotuloIdentifiqueAUnidadePeloCodigoCIBOuPelo',
            ),
            lin(
              [
                _campo(
                  u.insc,
                  'Inscrição imobiliária (IPTU)',
                  TamanhosServicosTributos.campoInscricaoImobiliariaIPTU,
                  travado: t,
                  mascara: _ate(30),
                  dicaMouse:
                      'Número do imóvel no cadastro do IPTU da prefeitura (está no carnê do IPTU). Opcional.',
                ),
                _campo(
                  u.cib,
                  'Código CIB',
                  TamanhosServicosTributos.campoCodigoCIB,
                  travado: t,
                  dicaMouse:
                      'Identificador nacional do imóvel no Cadastro Imobiliário Brasileiro (7 caracteres + dígito verificador, ex.: A3N8Z4F-Y). Não é a matrícula nem a inscrição do IPTU. Se não tiver CIB, use o endereço.',
                  // 9 = os 8 caracteres e o hífen opcional da máscara AAAAAAA-D; o núcleo remove o hífen.
                  mascara: _ate(9, maiusculo: true),
                ),
              ],
              quebra: true,
              idLayout: 'Grupo.cliente_form.lin.9',
            ),
            // Endereço na mesma ordem do cadastro do cliente: o CEP com a busca numa linha e o
            // resto embaixo, com as linhas terminando nas mesmas colunas.
            lin(
              [
                _campo(
                  u.cep,
                  'CEP',
                  TamanhosServicosTributos.campoCEP,
                  travado: t,
                  mascara: _soNumeros(8),
                ),
                BotaoBusca(
                  'Buscar CEP',
                  'cep_find.svg',
                  () => buscarCep(u),
                  inerte: t,
                  largura: TamanhosServicosTributos.botaoBuscarCEPUnidade.largura,
                  altura: TamanhosServicosTributos.botaoBuscarCEPUnidade.altura,
                  idLayout: TamanhosServicosTributos.botaoBuscarCEPUnidade.id,
                ),
              ],
              justa: true,
              idLayout: 'Locacao.unidade.cepEBusca',
            ),
            lin(
              [
                _campo(
                  u.lgr,
                  'Logradouro',
                  TamanhosServicosTributos.campoLogradouro,
                  travado: t,
                  mascara: _maiusculas,
                ),
                _campo(
                  u.nro,
                  'Número',
                  TamanhosServicosTributos.campoNumero,
                  travado: t,
                ),
                _campo(
                  u.cpl,
                  'Complemento',
                  TamanhosServicosTributos.campoComplementoUnidade,
                  travado: t,
                  mascara: _maiusculas,
                ),
              ],
              quebra: true,
              idLayout: 'Locacao.unidade.logradouro',
            ),
            _campo(
              u.bairro,
              'Bairro',
              TamanhosServicosTributos.campoBairro,
              travado: t,
              mascara: _maiusculas,
            ),
            // Fixo acima das parcelas, como o "Adicionar unidade" acima das unidades.
            if (locacao)
              Botao.contorno(
                'Adicionar parcela fora da base IBS/CBS',
                icone: Icones.incluir,
                desabilitado: t || u.parcelas.length >= maxParcelasPorUnidade,
                aoClicar: () => adicionarParcela(u, i),
                largura: TamanhosServicosTributos.botaoParcelaForaDaBaseIPTUCondominio.largura,
                altura: TamanhosServicosTributos.botaoParcelaForaDaBaseIPTUCondominio.altura,
                idLayout: 'TamanhosServicosTributos.botaoParcelaForaDaBaseIPTUCondominio',
              ),
            if (locacao)
              for (final (n, p) in u.parcelas.indexed)
                _item(p, _cartaoParcela(u, p, n, travado: t)),
            if (locacao &&
                u.parcelas.any((p) => p.tipo.valor == '04') &&
                _textoDoRedutor(i) != null)
              Tx(
                _textoDoRedutor(i)!,
                tam: Letra.apoio,
                cor: cinza,
                idLayout: 'Locacao.unidade.redutorDoMes',
              ),
          ],
          justa: true,
          idLayout: 'Locacao.unidade.dados',
        ),
      ),
    );
  }

  /// Título de um cartão que a pessoa nomeia (unidade, parcela): ícone, nome e o lápis.
  Widget _cabecalhoDoCartao({
    required IconData icone,
    required Color cor,
    required String nome,
    required String dica,
    required bool travado,
    required VoidCallback aoEditar,
    required String id,
  }) => lin(
    [
      Ico(icone, cor: cor, tamanho: 18, idLayout: '$id.icone'),
      Tx(nome, peso: FontWeight.bold, idLayout: '$id.nomeNoCartao'),
      BotaoIcone(
        Icones.editar,
        dica: dica,
        desabilitado: travado,
        largura: Medida.botaoDaLinha,
        altura: Medida.botaoDaLinha,
        estilo: estiloBotaoDaLinha,
        aoClicar: aoEditar,
        idLayout: '$id.lapis',
      ),
    ],
    espaco: 6,
    idLayout: '$id.cabecalho',
  );

  /// Uma parcela fora da base: cartão dentro do da unidade, um tom mais escuro, com o nome
  /// no título e, embaixo, o tipo e o valor.
  Widget _cartaoParcela(
    UnidadeImovel u,
    ParcelaForaDaBase p,
    int i, {
    required bool travado,
  }) {
    final t = travado;
    final redutor = p.tipo.valor == '04';
    return Builder(
      builder: (context) => Ct(
        cor: corCartaoInterno,
        borda: Border.all(color: Theme.of(context).colorScheme.outlineVariant),
        raio: BorderRadius.circular(10),
        padding: const EdgeInsets.fromLTRB(12, 6, 12, 12),
        idLayout: 'Locacao.parcela.quadro',
        child: col(
          [
            _cabecalhoDoCartao(
              icone: Icons.sell_outlined,
              cor: Theme.of(context).colorScheme.primary,
              nome: p.rotulo(i),
              dica: 'Renomear ou excluir a parcela',
              travado: t,
              aoEditar: () => editarParcela(u, p),
              id: 'Locacao.parcela',
            ),
            lin(
              [
                _lista(
                  p.tipo,
                  'Parcela fora da base do IBS/CBS',
                  TamanhosServicosTributos.campoParcelaForaDaBaseDoIBSCBS,
                  travado: t,
                  aoSelecionar: (_) => redesenhar(),
                ),
                _campo(
                  p.valor,
                  // Redutor social em branco: o que cabe no mês para o imóvel, calculado na
                  // emissão (descontado o que outras notas já usaram). O campo vazio diz
                  // "Automático"; com foco ou valor, a borda volta a dizer "Valor".
                  redutor ? 'Automático' : 'Valor',
                  TamanhosServicosTributos.campoValorR,
                  travado: t,
                  foco: p.focoValor,
                  mascara: brlOuVazio,
                  rotuloNaBorda: redutor ? 'Valor' : null,
                  dicaMouse: redutor
                      ? 'Em branco, o Baiacu calcula na emissão o que ainda cabe no mês para este '
                            'imóvel, descontado o que outras notas do mesmo aluguel já usaram.'
                      : null,
                ),
              ],
              quebra: true,
              idLayout: 'Locacao.parcela.tipoEValor',
            ),
            if (p.tipo.valor == '99')
              _campo(
                p.descricao,
                'Descrição da parcela',
                TamanhosServicosTributos.campoDescricaoDaParcela,
                travado: t,
                foco: p.focoDescricao,
                mascara: _ate(150),
              ),
          ],
          justa: true,
          idLayout: 'Locacao.parcela',
        ),
      ),
    );
  }

  /// Condomínio: cobranças (a soma é o valor da nota) e descontos.
  List<Widget> blocoCobrancas({
    required bool travado,
    required Widget Function(String) titulo,
  }) {
    final t = travado;
    final cinza = Colors.grey.shade600;
    return [
      titulo('Cobranças'),
      for (final x in cobrancas)
        _item(
          x,
          col(
            [
              lin(
                [
                  _lista(
                    x.tipo,
                    'Tipo de cobrança',
                    TamanhosServicosTributos.campoTipoDeCobranca,
                    travado: t,
                    aoSelecionar: (_) {
                      x.acertarDetalhes();
                      redesenhar();
                    },
                  ),
                  // Com detalhamento, o valor da cobrança é a soma dos itens: só se vê.
                  _campo(
                    x.valor,
                    'Valor',
                    TamanhosServicosTributos.campoValorR2,
                    travado: t || x.detalhes.isNotEmpty,
                    mascara: brlOuVazio,
                    aoMudar: (_) => redesenhar(),
                  ),
                  comDica(
                    'Opcional: reparte esta cobrança em itens (energia, água, IPTU…). O valor da cobrança '
                    'passa a ser a soma deles.',
                    Botao.texto(
                      'Detalhar',
                      icone: Icons.playlist_add,
                      desabilitado: t || x.detalhes.length >= maxDetalhesPorCobranca,
                      aoClicar: () {
                        if (x.detalhes.any((y) => y.vazio)) {
                          app.toast(
                            'Preencha o item vazio antes de adicionar outro.',
                            erro: true,
                          );
                          return;
                        }
                        x.detalhes.add(DetalheCobranca(const {}, x.tipo.valor));
                        redesenhar();
                      },
                      largura: TamanhosServicosTributos.botaoDetalhar.largura,
                      altura: TamanhosServicosTributos.botaoDetalhar.altura,
                      idLayout: 'TamanhosServicosTributos.botaoDetalhar',
                    ),
                  ),
                  BotaoIcone(
                    Icones.excluir,
                    dica: 'Remover cobrança',
                    desabilitado: t,
                    aoClicar: () {
                      cobrancas.remove(x);
                      x.soltar();
                      redesenhar();
                    },
                    idLayout: 'TamanhosServicosTributos.botaoRemover2',
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.cliente_form.lin.12',
              ),
              if (x.tipo.valor == '99')
                _campo(
                  x.descricao,
                  'Descrição da cobrança',
                  TamanhosServicosTributos.campoDescricaoDaCobranca,
                  travado: t,
                  mascara: _ate(150),
                ),
              for (final y in x.detalhes)
                _item(
                  y,
                  Ct(
                    padding: const EdgeInsets.only(left: 28),
                    child: col(
                      [
                        lin(
                          [
                            _lista(
                              y.tipo,
                              'Tipo de detalhe',
                              TamanhosServicosTributos.campoTipoDeDetalhe,
                              travado: t,
                              aoSelecionar: (_) => redesenhar(),
                            ),
                            _campo(
                              y.valor,
                              'Valor',
                              TamanhosServicosTributos.campoValorDoItemR,
                              travado: t,
                              mascara: brlOuVazio,
                              aoMudar: (_) {
                                x.somar();
                                redesenhar();
                              },
                            ),
                            BotaoIcone(
                              Icones.excluir,
                              dica: 'Remover item',
                              desabilitado: t,
                              aoClicar: () {
                                x.detalhes.remove(y);
                                y.soltar();
                                x.somar();
                                redesenhar();
                              },
                              idLayout: 'TamanhosServicosTributos.botaoRemoverItem',
                            ),
                          ],
                          quebra: true,
                          idLayout: 'Grupo.cliente_form.lin.13',
                        ),
                        if (y.tipo.valor == '999')
                          _campo(
                            y.descricao,
                            'Descrição do detalhe',
                            TamanhosServicosTributos.campoDescricaoDoDetalhe,
                            travado: t,
                            mascara: _ate(150),
                          ),
                      ],
                      justa: true,
                      idLayout: 'Locacao.cobranca.detalhe',
                    ),
                  ),
                ),
            ],
            justa: true,
            idLayout: 'Locacao.cobranca',
          ),
        ),
      lin(
        [
          Botao.contorno(
            'Adicionar cobrança',
            icone: Icones.incluir,
            desabilitado: t || cobrancas.length >= maxCobrancas,
            aoClicar: () {
              if (cobrancas.any((x) => x.vazia)) {
                app.toast('Preencha a cobrança vazia antes de adicionar outra.', erro: true);
                return;
              }
              cobrancas.add(CobrancaCondominio(const {}));
              redesenhar();
            },
            largura: TamanhosServicosTributos.botaoAdicionarCobranca.largura,
            altura: TamanhosServicosTributos.botaoAdicionarCobranca.altura,
            idLayout: 'TamanhosServicosTributos.botaoAdicionarCobranca',
          ),
          Tx(
            'Valor da nota: ${decimalBrl(somaDe(cobrancas.map((x) => x.valor.text)))}',
            tam: Letra.apoio,
            cor: cinza,
            largura: TamanhosServicosTributos
                .rotuloValorDaNotaDecimalBrlSomaDeCobrancasMapX
                .largura,
            altura: TamanhosServicosTributos
                .rotuloValorDaNotaDecimalBrlSomaDeCobrancasMapX
                .altura,
            idLayout: 'TamanhosServicosTributos.rotuloValorDaNotaDecimalBrlSomaDeCobrancasMapX',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.cliente_form.lin.14',
      ),
      titulo('Descontos do condomínio'),
      for (final x in descontosCond)
        _item(
          x,
          lin(
            [
              _lista(
                x.tipo,
                'Tipo de desconto',
                TamanhosServicosTributos.campoTipoDeDesconto,
                travado: t,
                aoSelecionar: (_) => redesenhar(),
              ),
              _campo(
                x.descricao,
                'Descrição do desconto',
                TamanhosServicosTributos.campoDescricaoDoDesconto,
                travado: t,
                mascara: _ate(150),
              ),
              _campo(
                x.valor,
                'Valor',
                TamanhosServicosTributos.campoValorR3,
                travado: t,
                mascara: brlOuVazio,
                aoMudar: (_) => redesenhar(),
              ),
              BotaoIcone(
                Icones.excluir,
                dica: 'Remover desconto',
                desabilitado: t,
                aoClicar: () {
                  descontosCond.remove(x);
                  x.soltar();
                  redesenhar();
                },
                idLayout: 'TamanhosServicosTributos.botaoRemover3',
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.cliente_form.lin.15',
          ),
        ),
      Botao.contorno(
        'Adicionar desconto',
        icone: Icones.incluir,
        desabilitado: t || descontosCond.length >= maxDescontosCondominio,
        aoClicar: () {
          if (descontosCond.any((x) => x.vazio)) {
            app.toast('Preencha o desconto vazio antes de adicionar outro.', erro: true);
            return;
          }
          descontosCond.add(DescontoCondominio(const {}));
          redesenhar();
        },
        largura: TamanhosServicosTributos.botaoAdicionarDesconto.largura,
        altura: TamanhosServicosTributos.botaoAdicionarDesconto.altura,
        idLayout: 'TamanhosServicosTributos.botaoAdicionarDesconto',
      ),
    ];
  }

  /// Locação de bens móveis: uma linha por bem.
  List<Widget> blocoBens({
    required bool travado,
    required Widget Function(String) titulo,
  }) {
    final t = travado;
    return [
      divisor(),
      titulo('Bens móveis locados'),
      Tx(
        'Layout novo da NFS-e (NT 009). Informe cada bem locado.',
        tam: Letra.apoio,
        cor: Colors.grey.shade600,
        largura: TamanhosServicosTributos.rotuloLeiauteNovoDaNFSENT009Informe.largura,
        altura: TamanhosServicosTributos.rotuloLeiauteNovoDaNFSENT009Informe.altura,
        idLayout: 'TamanhosServicosTributos.rotuloLeiauteNovoDaNFSENT009Informe',
      ),
      for (final x in bens)
        _item(
          x,
          lin(
            [
              _campo(
                x.ncm,
                'NCM',
                TamanhosServicosTributos.campoNCM,
                travado: t,
                mascara: _soNumeros(8),
              ),
              _campo(
                x.descricao,
                'Descrição do bem',
                TamanhosServicosTributos.campoDescricaoDoBem,
                travado: t,
                mascara: _ate(150),
              ),
              _campo(
                x.quantidade,
                'Quantidade',
                TamanhosServicosTributos.campoQuantidade,
                travado: t,
                mascara: _soNumeros(3),
              ),
              BotaoIcone(
                Icones.excluir,
                dica: 'Remover bem',
                desabilitado: t,
                aoClicar: () {
                  bens.remove(x);
                  x.soltar();
                  redesenhar();
                },
                idLayout: 'TamanhosServicosTributos.botaoRemover4',
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.cliente_form.lin.16',
          ),
        ),
      Botao.contorno(
        'Adicionar bem',
        icone: Icones.incluir,
        desabilitado: t || bens.length >= maxBensMoveis,
        aoClicar: () {
          if (bens.any((x) => x.vazio)) {
            app.toast('Preencha o bem vazio antes de adicionar outro.', erro: true);
            return;
          }
          bens.add(BemLocado(const {}));
          redesenhar();
        },
        largura: TamanhosServicosTributos.botaoAdicionarBem.largura,
        altura: TamanhosServicosTributos.botaoAdicionarBem.altura,
        idLayout: 'TamanhosServicosTributos.botaoAdicionarBem',
      ),
    ];
  }
}
