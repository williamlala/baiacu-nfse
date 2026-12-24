/// Tela EMITIR: cliente, serviço, descrição e valor; a expansão "Mais campos" com a
/// tributação do serviço; pré-visualização, emissão, fila de contingência e substituição.
library;

import 'dart:async';
import 'dart:convert' show jsonEncode;
import 'dart:math' as math;
import 'package:flutter/foundation.dart' show setEquals;

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../app/correio.dart';
import '../app/doacao.dart';
import '../app/copiar.dart';
import '../app/relogio.dart';
import '../app/sistema.dart';
import '../app/xml_ilegivel.dart';
import '../escala.dart' show quandoOcioso;
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';
import '../kit/menu_suspenso.dart' show aquecerMenuSuspenso;
import '../tema.dart';
import 'busca_cliente.dart';

import 'log_emissao.dart';
import 'municipios.dart';
import 'previa_emissao.dart';
import 'reforma.dart';
import 'periodo.dart'
    show abrirCompetencia, abrirDataEmissao, abrirVencimento, dataBr, dataIso;
import 'servico_extras.dart';
import 'pagamentos_dados.dart' show reais;
import 'vincular_pagamento.dart';
import 'cliente_form.dart' show abrirCliente;
import 'consultar.dart' show abrirDanfse, baixarXmlDaNota;

/// O valor a receber estimado, em centavos. [iss]: o ISS retido que já saiu dele; [semIss]: há retenção,
/// mas ela ainda não saiu.
typedef _ValorAReceber = ({int centavos, int ibsCbs, int iss, bool semIss, String falta});

/// Chave da opção "Todos"/"Todas" das listas de filtro.
const todos = '*';
const semGrupo = '(Sem grupo)';
const rotuloPlataformaDigital =
    'Operação de plataforma digital (art. 22 da LC 214/2025)';
const dicaPlataformaDigital =
    'Usa o prazo específico para exigir os campos de IBS/CBS em serviços '
    'prestados ou intermediados por plataforma digital nas hipóteses legais.';

// Enumerações oficiais (XSD v1.01) das listas de tributação — as mesmas do cadastro do
// cliente e da expansão "Mais campos".
const cstOpcoes = [
  ('00', '00 - Nenhum'),
  ('01', '01 - Operação Tributável com Alíquota Básica'),
  ('02', '02 - Operação Tributável com Alíquota Diferenciada'),
  ('04', '04 - Monofásica - Revenda a Alíquota Zero'),
  ('05', '05 - Operação por Substituição Tributária'),
  ('06', '06 - Operação a Alíquota Zero'),
  ('07', '07 - Operação Isenta'),
  ('08', '08 - Operação sem Incidência'),
  ('09', '09 - Operação com Suspensão'),
  ('49', '49 - Outras Operações de Saída'),
  ('99', '99 - Outras Operações'),
];
const retOpcoes = [
  ('0', 'PIS/COFINS/CSLL Não Retidos'),
  ('1', 'PIS/COFINS Retidos'),
  ('2', 'PIS/COFINS Não Retidos'),
  ('3', 'PIS/COFINS/CSLL Retidos'),
  ('4', 'PIS/COFINS Retidos, CSLL Não Retido'),
  ('5', 'PIS Retido, COFINS/CSLL Não Retido'),
  ('6', 'COFINS Retido, PIS/CSLL Não Retido'),
  ('7', 'PIS Não Retido, COFINS/CSLL Retidos'),
  ('8', 'PIS/COFINS Não Retidos, CSLL Retido'),
  ('9', 'COFINS Não Retido, PIS/CSLL Retidos'),
];
const issOpcoes = [
  ('1', '1 - Operação tributável'),
  ('2', '2 - Imunidade'),
  ('3', '3 - Exportação de serviço'),
  ('4', '4 - Não Incidência'),
];
const retIssOpcoes = [
  ('1', '1 - Não Retido'),
  ('2', '2 - Retido pelo Tomador'),
  ('3', '3 - Retido pelo Intermediário'),
];

// Catálogos (Código de Tributação Nacional: 338 opções; Item da NBS: 918): a lista inteira
// só existe enquanto o campo está EDITÁVEL; travado, o campo guarda só a opção em uso.
final Map<String, List<(String, String)>> _catalogoPares = {};
final Map<String, Map<String, String>> _catalogoTextos = {};

List<(String, String)> catalogoPares(String tipo) => _catalogoPares.putIfAbsent(
  tipo,
  () => jaPares(
    tipo == 'tribnac' ? 'catalogo.tribnac_options' : 'catalogo.nbs_options',
  ),
);

String? catalogoTexto(String tipo, String codigo) =>
    _catalogoTextos.putIfAbsent(
      tipo,
      () => {for (final (c, t) in catalogoPares(tipo)) c: t},
    )[codigo];

/// Largura do menu das listas de catálogo (mais largo que o campo: os textos são longos).
const larguraMenuCatalogo = 660.0;

bool _catalogosAquecidos = false;

/// Uma vez por execução, com a tela parada: os textos dos dois catálogos são medidos de
/// antemão, para a lista abrir na hora já na primeira vez.
void aquecerCatalogos(BuildContext context) {
  if (_catalogosAquecidos) return;
  _catalogosAquecidos = true;
  for (final tipo in const ['tribnac', 'nbs']) {
    quandoOcioso(() {
      if (context.mounted) {
        aquecerMenuSuspenso(context, [
          for (final (_, texto) in catalogoPares(tipo)) texto,
        ], larguraMenu: larguraMenuCatalogo);
      }
      return false;
    });
  }
}

/// Lista suspensa de catálogo: nasce enxuta; a lista inteira entra em [encher].
class Catalogo {
  Catalogo(this.tipo);
  final String tipo;
  final Suspensa dd = Suspensa();
  bool cheio = false;

  /// Os códigos que a lista oferece; vazio: a tabela inteira.
  Set<String> _so = const {};

  /// Deixa na lista só os [codigos] (o NBS do aluguel, pelo Anexo VIII); vazio: a tabela inteira. O código
  /// em uso fora deles continua no campo, marcado. True se a lista mudou.
  bool limitar(Set<String> codigos) {
    if (setEquals(_so, codigos)) return false;
    _so = codigos;
    if (cheio) {
      cheio = false;
      encher();
    }
    return true;
  }

  /// O código em uso não está entre os que a lista oferece.
  bool get fora => _so.isNotEmpty && (dd.valor ?? '').isNotEmpty && !_so.contains(dd.valor);

  void por(String valor) {
    if (!cheio) {
      final texto = valor.isEmpty ? null : catalogoTexto(tipo, valor);
      dd.opcoes = valor.isEmpty
          ? const []
          : [
              texto != null
                  ? Opcao(valor, texto)
                  : Opcao(valor, '$valor - Fora da lista atual', legado: true),
            ];
      dd.por(valor);
      dd.dica = (dd.texto ?? '').isEmpty ? null : dd.texto;
      return;
    }
    var ops = dd.opcoes;
    if (ops.any((o) => o.legado))
      ops = [
        for (final o in ops)
          if (!o.legado) o,
      ];
    if (valor.isNotEmpty && ops.every((o) => o.chave != valor)) {
      ops = [
        ...ops,
        Opcao(valor, '$valor - Fora da lista atual', legado: true),
      ];
    }
    dd.opcoes = ops;
    dd.por(valor);
    dd.dica = (dd.texto ?? '').isEmpty ? null : dd.texto;
  }

  /// Carrega a lista INTEIRA (o campo ficou editável). True se carregou agora.
  bool encher() {
    if (cheio) return false;
    final valor = dd.valor ?? '';
    final todas = opcoesDe(catalogoPares(tipo));
    dd.opcoes = _so.isEmpty
        ? todas
        : [
            for (final o in todas)
              if (_so.contains(o.chave)) o,
          ];
    cheio = true;
    por(valor);
    return true;
  }

  /// Volta a guardar só a opção em uso (o campo travou). True se enxugou agora.
  bool enxugar() {
    if (!cheio) return false;
    cheio = false;
    por(dd.valor ?? '');
    return true;
  }
}

/// Rótulos das listas em que o usuário digitou algo sem escolher um item.
List<String> naoSelecionadas(List<(Suspensa, String)> listas) {
  final pendentes = <String>[];
  for (final (dd, rotulo) in listas) {
    final anterior = dd.temAnterior ? dd.anterior : null;
    if (anterior != null &&
        dd.valor == null &&
        (dd.texto ?? '').trim().isEmpty) {
      dd.por(anterior);
    }
    final texto = dd.texto;
    if (texto == null) continue;
    final digitado = texto.trim();
    String? escolhido;
    for (final o in dd.opcoes) {
      if (o.chave == dd.valor) {
        escolhido = o.texto;
        break;
      }
    }
    if ((dd.valor != null && digitado != escolhido) ||
        (digitado.isNotEmpty && dd.valor == null)) {
      pendentes.add(rotulo);
    }
  }
  return pendentes;
}

/// Retrato do contexto de uma emissão (nada de ler a tela depois que ela começou).
typedef _Contexto = ({
  String op,
  String prest,
  String amb,
  String tomador,
  String slug,
  String xnome,
  Map<String, dynamic>? subst,
});

class TelaEmitir extends StatefulWidget {
  const TelaEmitir({super.key, required this.app});
  final App app;

  @override
  State<TelaEmitir> createState() => EmitirState();
}

class EmitirState extends State<TelaEmitir> with TelaGuardada<TelaEmitir> {
  @override
  App get app => widget.app;

  @override
  int get indiceDaTela => 0;

  /// A tela Emitir em uso (a Consulta inicia a substituição por aqui).
  static EmitirState? atual;

  /// A hora do computador. Só os testes trocam, para abrir a tela em outra data.
  static DateTime Function() relogio = DateTime.now;

  // ---- estado da emissão -------------------------------------------------------- //
  Map<String, dynamic>? servico; // serviço carregado
  String? tomador; // documento do cliente selecionado
  String? slug; // serviço selecionado
  String xnome = ''; // razão social do cliente (para a confirmação)
  /// Substituição em andamento: a próxima emissão carrega o grupo <subst>.
  Map<String, dynamic>? subst;
  bool _travaUi = false; // trava de reentrância do botão Emitir
  bool _emitindo = false;
  Set<String>? gruposSel; // filtro de grupos (nulo = todos)
  String? _tomCarregadoPrest;

  // ---- controles ------------------------------------------------------------------ //
  final ddTomador = Suspensa();
  final ddServico = Suspensa();
  final ddGrupo = Suspensa(valor: todos, opcoes: const [Opcao(todos, 'Todos')])
    ..por(todos);
  List<(String, String, String)> _tomTodos =
      []; // (doc, texto, texto normalizado)
  Timer? _ddTimer; // restauração adiada do campo do cliente
  String? _tomAnterior;

  /// A pessoa saiu do campo Cliente deixando parte de um nome: o formulário espera a escolha.
  bool _nomePelaMetade = false;

  final xDesc = TextEditingController();
  final vServ = TextEditingController();
  final dataCompetencia = TextEditingController(text: dataBr(relogio()));

  /// Data de emissão (dhEmi). Automática (vale o "agora" do núcleo, mesmo com a tela aberta de
  /// um dia para o outro) até a pessoa escolher outra data; volta ao automático depois de cada
  /// emissão e ao limpar a tela. Só no Baiacu para Windows por enquanto.
  final dataEmissao = TextEditingController(text: dataBr(relogio()));
  bool _dataEmissaoManual = false;

  /// O calendário da Data de emissão está aberto: só então o campo sai do apagado.
  bool _editandoDataEmissao = false;

  /// Vencimento original (dVencOrig) da locação de imóvel e do condomínio, a cada emissão:
  /// vem do cadastro do serviço e pode mudar (pagamento em atraso, conta vinculada).
  final vencOriginal = TextEditingController();
  bool _vencManual = false;

  /// Pagamentos vinculados a esta emissão (opcional; vão para o módulo Pagamentos).
  VinculoPagamento? _vinculo;

  /// O valor da nota ([_retratoDoValor]) com que o vínculo foi feito.
  String _retratoDoVinculo = '';
  // Descontos da nota (R$), informados a cada emissão como o valor. O incondicionado reduz as
  // bases de cálculo; o condicionado, só o valor líquido.
  final vDescInc = TextEditingController();
  final vDescCond = TextEditingController();
  final cTribNac = Catalogo('tribnac');
  final cNbs = Catalogo('nbs');
  final cLoc = TextEditingController();
  final cTribMun = TextEditingController();

  Suspensa _trib(List<(String, String)> ops) =>
      Suspensa(valor: ops.first.$1, opcoes: opcoesDe(ops))..por(ops.first.$1);

  late final ddCst = _trib(cstOpcoes);
  late final ddRet = _trib(retOpcoes);
  late final ddIss = _trib(issOpcoes);
  late final ddRetIss = _trib(retIssOpcoes);
  bool rtcPlataformaDigital = false;
  final rtcIndDest = Suspensa(
    opcoes: const [Opcao('0', 'Sim'), Opcao('1', 'Não')],
  );
  late final rtcIndOp = Suspensa(opcoes: _opcoesRtc('catalogo.indop_options'));
  late final rtcCst = Suspensa(opcoes: _opcoesRtc('catalogo.cst_options'));

  /// As listas do IBS/CBS vêm da tabela escolhida para o ambiente, vigente na competência.
  Map<String, Object?> get _escopoTabelas => {
    'ambiente': app.ambiente,
    'data': _competencia ?? '',
  };

  List<Opcao> _opcoesRtc(String metodo, [Map<String, Object?> extra = const {}]) =>
      opcoesDe(jaPares(metodo, {..._escopoTabelas, ...extra}));

  String _tabelasVistas = '';

  /// Refaz as listas do IBS/CBS quando o ambiente, a competência ou as tabelas mudam. O código
  /// em uso continua escolhido mesmo fora da tabela (a prévia avisa).
  void _atualizarTabelasRtc() {
    final chave = '${app.ambiente}|${_competencia ?? ''}|${app.revisaoTabelas}';
    if (chave == _tabelasVistas) return;
    _tabelasVistas = chave;
    _atualizarCompatibilidade();
    // A troca de tabela não tira um código escolhido: fora do Anexo VIII, as listas passam a
    // mostrar todos (como ao abrir um serviço salvo assim).
    if (_foraDoAnexo('indop', rtcIndOp.valor) ||
        _foraDoAnexo('csts', rtcCst.valor) ||
        _foraDoAnexo('cclasstrib', rtcClasse.valor)) {
      _mostrarTodosTributos = true;
    }
    _filtrarTributos();
  }

  Set<String> _previstosNoAnexo(String chave) => {
    for (final v in (_compat[chave] as List?) ?? const []) '$v',
  };

  bool _foraDoAnexo(String chave, String? codigo) {
    if (codigo == null || codigo.isEmpty) return false;
    final previstos = _previstosNoAnexo(chave);
    return previstos.isNotEmpty && !previstos.contains(codigo);
  }

  /// As opções previstas no Anexo VIII para o NBS e o código de tributação (todas, com "Mostrar
  /// todos" marcado ou sem correlação conhecida).
  List<Opcao> _filtradas(List<Opcao> todas, String chave) {
    final previstos = _mostrarTodosTributos ? const <String>{} : _previstosNoAnexo(chave);
    return previstos.isEmpty
        ? todas
        : [
            for (final o in todas)
              if (previstos.contains(o.chave)) o,
          ];
  }

  void _atualizarCompatibilidade() {
    try {
      _compat = jaMapa('catalogo.compatibilidade', {
        ..._escopoTabelas,
        'nbs': cNbs.dd.valor ?? '',
        'trib_nac': cTribNac.dd.valor ?? '',
      });
    } catch (_) {
      _compat = const {};
    }
    if (cNbs.limitar(_previstosNoAnexo('nbs'))) cNbs.dd.avisar();
  }

  /// Como no cadastro: o código em uso fora da tabela continua (marcado); o que o filtro do
  /// Anexo VIII tirou sai da escolha.
  void _aplicarAnexo(Suspensa campo, List<Opcao> todas, String chave) {
    final atual = campo.valor;
    final lista = _filtradas(todas, chave);
    campo.opcoes = todas.any((o) => o.chave == atual) ? lista : comCodigoEmUso(lista, atual);
    campo.por(campo.opcoes.any((o) => o.chave == atual) ? atual : null);
    campo.avisar();
  }

  /// Refaz as três listas do IBS/CBS e os avisos de correlação.
  void _filtrarTributos() {
    _aplicarAnexo(rtcIndOp, _opcoesRtc('catalogo.indop_options'), 'indop');
    _aplicarAnexo(rtcCst, _opcoesRtc('catalogo.cst_options'), 'csts');
    _classes(rtcCst.valor ?? '', rtcClasse.valor ?? '');
  }

  void _recalcularAvisosTributos() {
    var avisos = <String>[];
    try {
      avisos = ja<List>('catalogo.avisos_correlacao', {
        ..._escopoTabelas,
        'cst': rtcCst.valor ?? '',
        'trib_nac': cTribNac.dd.valor ?? '',
        'nbs': cNbs.dd.valor ?? '',
        'indop': rtcIndOp.valor ?? '',
        'cclasstrib': rtcClasse.valor ?? '',
      }).cast<String>();
    } catch (_) {
      avisos = [];
    }
    final cst = rtcCst.valor;
    if (_foraDoAnexo('csts', cst)) {
      avisos.add(
        'A situação tributária $cst não está prevista para o NBS ${cNbs.dd.valor} no Anexo VIII.',
      );
    }
    _avisosTributos = avisos;
    try {
      _explicacaoIbsCbs = ja<String>('catalogo.explicacao_ibs_cbs', {
        'cclasstrib': rtcClasse.valor ?? '',
      });
    } catch (_) {
      _explicacaoIbsCbs = '';
    }
  }

  /// Algo mudou no editor do imóvel, do condomínio ou dos bens. No condomínio, o valor e os
  /// descontos da nota são as somas das cobranças e dos descontos (como o núcleo calcula).
  /// Último vencimento do serviço lido de "Mais campos" (ver `_recalcularVencimento`).
  Object? _vencDosExtras;

  // ---- redutor social: o valor do mês e o que já foi usado em cada imóvel ------------------ //
  Timer? _redutorEspera;
  String _redutorPedido = '';

  /// Consulta, sem pressa, quanto do redutor social ainda cabe em cada unidade (o cartão da
  /// unidade mostra). Só na locação com a parcela 04; a mesma consulta não se repete.
  void _agendarRedutor() {
    if (!_imovel || !extras.temRedutor) {
      _redutorPedido = '';
      _redutorEspera?.cancel();
      extras.redutor = null; // quem chamou (_recalcular) redesenha
      return;
    }
    final venc = lerDataDoCampo(vencOriginal.text);
    final args = <String, Object?>{
      'prestador': app.prestador,
      'ambiente': app.ambiente,
      'competencia': _competencia ?? dataIso(relogio()),
      'vencimento': venc == null ? '' : dataIso(venc),
      'copropriedade': extras.fLocCoprop.text.trim().replaceAll(',', '.'),
      'substituida': '${subst?['chave'] ?? ''}',
      'imoveis': extras.imoveisDoRedutor(),
    };
    final pedido = jsonEncode(args);
    if (pedido == _redutorPedido) return;
    _redutorPedido = pedido;
    _redutorEspera?.cancel();
    _redutorEspera = Timer(const Duration(milliseconds: 400), () {
      chamar<Map>('redutor.disponivel', args).then(
        (v) {
          if (!mounted || pedido != _redutorPedido) return;
          setState(() => extras.redutor = Map<String, dynamic>.from(v));
        },
        onError: (Object e) {
          if (!mounted || pedido != _redutorPedido) return;
          registrar('Redutor social: não foi possível consultar o que cabe no mês: $e', nivel: 'warning');
          setState(() => extras.redutor = null);
        },
      );
    });
  }

  void _aoMudarExtras() {
    if (!mounted) return;
    // Mudou o vencimento do serviço em "Mais campos": o do cabeçalho (o que vai na nota) segue.
    if (extras.vencimentoNaTela() != _vencDosExtras) _recalcularVencimento();
    if (_condominio) {
      final v = extras.valoresDoCondominio();
      vServ.text = decimalBrl(v.servico);
      vDescInc.text = decimalBrl(v.incondicionado);
      vDescCond.text = decimalBrl(v.condicionado);
    }
    _recalcular();
  }
  final rtcClasse = Suspensa();
  final destTipo = Suspensa(
    opcoes: const [Opcao('CNPJ', 'CNPJ'), Opcao('CPF', 'CPF')],
  );
  final destDoc = TextEditingController();
  final destNome = TextEditingController();
  final destMun = TextEditingController();
  final destCep = TextEditingController();
  final destLgr = TextEditingController();
  final destNro = TextEditingController();
  final destCpl = TextEditingController();
  final destBairro = TextEditingController();

  final pPis = TextEditingController();
  final pCofins = TextEditingController();
  final pIrrf = TextEditingController();
  final pCsll = TextEditingController();
  final pFed = TextEditingController();
  final pEst = TextEditingController();
  final pMun = TextEditingController();

  final lBase = TextEditingController();
  final lPis = TextEditingController();
  final lCofins = TextEditingController();
  final lIrrf = TextEditingController();
  final lCsll = TextEditingController();
  final lContrib = TextEditingController();
  final lFed = TextEditingController();
  final lEst = TextEditingController();
  final lMun = TextEditingController();

  bool cbContrib = true;

  /// Intermediário, locação de imóvel, condomínio e bens móveis: o mesmo editor da aba Serviço
  /// do cadastro (servico_extras.dart). O "Mais campos" espelha o cadastro do serviço inteiro.
  late final extras = ExtrasServico(
    app: app,
    redesenhar: _aoMudarExtras,
    onde: 'Emitir',
    compacto: true,
    // O município do imóvel e o local da operação são o mesmo.
    aoMudarMunicipio: (m) {
      if (_imovel || _condominio) cLoc.text = m;
    },
  );

  // ---- Anexo VIII (correlação NBS × cIndOp × CST × cClassTrib), como no cadastro ------------ //
  /// Marcado: as listas do IBS/CBS mostram todos os códigos, não só os previstos no Anexo VIII.
  bool _mostrarTodosTributos = false;
  Map<String, dynamic> _compat = const {};
  List<String> _avisosTributos = const [];

  /// O que a classificação faz com as alíquotas do IBS e da CBS ("Redução de 70%…"); '' sem ela.
  String _explicacaoIbsCbs = '';

  // ---- certificado de procurador (escolha lembrada por serviço) ------------------------- //
  /// Procuradores do prestador: chave = documento, texto = titular (documento).
  List<Opcao> _procuradores = const [];
  List<Map<String, dynamic>> _procuradoresInfo = const [];

  /// O prestador tem certificado próprio? Sem ele, as notas são sempre do procurador.
  bool _temCertProprio = true;
  bool cbProcurador = false;
  final ddProcurador = Suspensa();

  /// Aviso quando o serviço guardava um procurador que foi excluído.
  String _procuradorSumiu = '';
  // Nota com desconto incondicionado: as retenções saem do valor já sem ele (o que a lei manda
  // reter é sobre o montante a pagar) ou, desmarcado, do valor cheio do serviço.
  bool cbRetAbate = true;
  String? _dicaContrib;

  /// Retenção que deu R$ 0,00: ela não vai na nota (a SEFIN recusa retenção zerada, E0700).
  String? _avisoRetencaoZerada;
  bool _tribTravado = true;
  bool _tribAberto = false;

  /// Número da seleção de cliente e serviço em uso: cada troca (cliente, serviço, prestador,
  /// limpar) ganha um novo, e a resposta de uma leitura antiga é jogada fora.
  int _selecao = 0;

  /// Leituras do cliente ou do serviço a caminho (no Modo Cliente vão ao servidor). Com uma
  /// delas pendente, os campos ainda podem ser os do cliente ou serviço anterior: Emitir,
  /// Pré-visualizar e Salvar dados esperam.
  int _lendo = 0;
  int _leituraTomadores = 0;
  Future<void>? _ultimaLeituraTomadores;
  bool _salvandoTrib = false;
  bool _previsualizando = false;

  /// Conferência de quem assina, disparada quando os certificados do prestador mudam (o
  /// Emitir espera por ela). Resolve null quando a leitura falhou.
  Future<bool?>? _conferencia;
  // CST=00 zera a EXIBIÇÃO dos percentuais de PIS/COFINS e desmarca o checkbox de
  // contribuições; os valores reais ficam guardados aqui.
  bool _pctZero = false;
  String _pctZeroPis = '';
  String _pctZeroCofins = '';
  bool _contribZero = false;
  bool _contribZeroVal = true;
  bool _retZero = false;
  String _retZeroIrrf = '';
  String _retZeroCsll = '';
  Map<String, String> _tribGlob = {}; // percentuais herdados do prestador
  final _chaveExpansao = GlobalKey();
  final _expansao = ExpansibleController();

  @override
  void initState() {
    super.initState();
    atual = this;
    app.aoEntrar[0] = () {
      if (_tomCarregadoPrest != app.prestador) recarregarTomadores();
      // O dia pode ter virado com o programa aberto.
      if (subst == null) _virarODia();
      if (!_dataEmissaoManual) _dataEmissaoAutomatica();
      _aoMudarCertificados();
    };
    app.aoMudarCertificados.add(_aoMudarCertificados);
    app.aoTrocarPrestador.add(_aoTrocarPrestador);
    app.recarregarTelas.add(recarregarTomadores);
    app.escDaTela[0] = cancelarTributos;
    // O serviço aberto mostra os percentuais HERDADOS de quando foi carregado: recarrega
    // (sem perder a descrição e o valor já digitados).
    app.tributosDoPrestadorMudaram = () {
      if (servico != null && (slug ?? '').isNotEmpty && _tribTravado)
        unawaited(_descartarTributos());
    };
    app.emitirPara = (doc) => unawaited(_abrirPara(doc));
    app.aoAtualizar(_redesenhar);
    app.aoMudarGrupos.add(_aoMudarGrupos);
    app.aoMudarTabelas.add(_atualizarTabelasRtc);
    dataCompetencia.addListener(_atualizarTabelasRtc);
    dataCompetencia.addListener(_acertarFase);
    carregarServico(null);
    if (!app.semPrestador) recarregarTomadores();
    for (final c in _camposRascunho) {
      _camposIniciais[c] = c.text;
      c.addListener(_atualizar);
    }
  }

  void _redesenhar() {
    // O ambiente pode ter mudado (preferências do prestador).
    _atualizarTabelasRtc();
    _acertarFase();
    redesenhar();
  }

  void _aoMudarGrupos() {
    gruposSel = null;
    _tomCarregadoPrest = null;
  }

  /// O cadastro do cliente [doc] foi salvo: se é o cliente em uso aqui, recarrega a lista
  /// de serviços e o serviço carregado — senão a emissão gravaria o formulário antigo por
  /// cima do cadastro.
  Future<void> clienteSalvo(String doc) async {
    final t = tomador;
    if (t == null || t.isEmpty || soDoc(t) != doc) return;
    final selecao = ++_selecao;
    final prestador = app.prestador;
    List<Map<String, dynamic>> infos;
    try {
      final v = agoraLista('cadastro.list_servicos', {
        'prestador': prestador,
        'tomador': doc,
      });
      if (v is Future<List<Map<String, dynamic>>>) {
        // Só a leitura que vai ao servidor segura Emitir/Prévia; a do modo normal já veio.
        _lendo++;
        _atualizar();
        try {
          infos = await v;
        } finally {
          _lendo--;
          _atualizar();
        }
      } else {
        infos = v;
      }
    } catch (e) {
      if (selecao == _selecao && mounted) {
        // Sem a lista nova, o serviço na tela é o de antes da gravação: a emissão não o usa.
        servico = null;
        registrar('Falha ao reler os serviços do cliente: $e', nivel: 'error');
        app.toast('Não foi possível atualizar os serviços do cliente: $e', erro: true);
      }
      return;
    }
    if (selecao != _selecao || !mounted || tomador != t || app.prestador != prestador) {
      return;
    }
    ddServico.opcoes = [
      for (final i in infos)
        Opcao(i['slug'] as String, _ou(i['nome'], i['slug'] as String)),
    ];
    final atualSlug = infos.any((i) => i['slug'] == slug)
        ? slug
        : (infos.isEmpty ? null : infos.first['slug'] as String);
    ddServico.por(atualSlug);
    ddServico.avisar();
    await carregarServico(atualSlug);
  }

  void _aoTrocarPrestador() {
    gruposSel = null;
    ddTomador.por(null);
    subst = null; // substituição pendente era do prestador anterior
    limparFormulario();
  }

  @override
  void dispose() {
    for (final c in _camposRascunho) {
      c.removeListener(_atualizar);
    }
    if (atual == this) atual = null;
    _ddTimer?.cancel();
    _redutorEspera?.cancel();
    app.semAtualizar(_redesenhar);
    app.aoMudarTabelas.remove(_atualizarTabelasRtc);
    dataCompetencia.removeListener(_atualizarTabelasRtc);
    dataCompetencia.removeListener(_acertarFase);
    app.aoMudarCertificados.remove(_aoMudarCertificados);
    app.aoTrocarPrestador.remove(_aoTrocarPrestador);
    app.recarregarTelas.remove(recarregarTomadores);
    app.aoMudarGrupos.remove(_aoMudarGrupos);
    extras.descartar();
    _expansao.dispose();
    super.dispose();
  }

  void _atualizar() => redesenhar();

  // ---- substituição ---------------------------------------------------------------- //
  String get _textoSubst {
    final s = subst;
    if (s == null) return '';
    final motivo = substMotivos()[s['cMotivo'] ?? ''] ?? '';
    return 'SUBSTITUIÇÃO da NFS-e nº ${_ou(s['nNFSe'], '—')} — motivo '
        '${s['cMotivo']} ($motivo). Corrija os dados e clique em Emitir: a '
        'nota antiga será cancelada por substituição. Competência e códigos de '
        'serviço/local são mantidos da nota original (exigência da SEFIN).';
  }

  static String _ou(Object? v, String padrao) {
    final s = v?.toString() ?? '';
    return s.isEmpty ? padrao : s;
  }

  static Map<String, String>? _substMotivos;
  static Map<String, String> substMotivos() => _substMotivos ??= {
    for (final (c, r) in jaPares('emissao.subst_motivos')) c: r,
  };

  void cancelarSubstituicao() {
    final s = subst;
    if (s == null) return;
    registrar(
      'Substituição abandonada pelo usuário (chave antiga=${s['chave']})',
    );
    subst = null;
    // Recarrega o serviço do cadastro: desfaz os campos imutáveis da nota antiga que a
    // substituição havia forçado na tela (e re-trava a expansão).
    if ((tomador ?? '').isNotEmpty && (slug ?? '').isNotEmpty)
      unawaited(carregarServico(slug));
    app.atualizar();
    app.toast('Substituição cancelada — a próxima emissão volta a ser normal.');
  }

  List<List<String>> _imutaveis([Map<String, dynamic>? s]) => [
    for (final p in ((s ?? subst)?['imutaveis'] as List? ?? const []))
      [(p as List)[0] as String, p[1] as String],
  ];

  String? _imutavel(String nome) {
    for (final p in _imutaveis()) {
      if (p[0] == nome) return p[1];
    }
    return null;
  }

  /// Janela do "Substituir NFS-e": motivo + justificativa. Confirmar leva à tela Emitir com
  /// o cliente da nota carregado e o aviso de substituição ativo.
  void substituir(Map<String, dynamic> rec) {
    if (rec['cancelada'] == true ||
        ((rec['subst_por'] as String?) ?? '').isNotEmpty) {
      app.toast('Esta NFS-e já está cancelada/substituída.', erro: true);
      return;
    }
    final codigo = _ou(rec['tpAmb'], _ou(rec['ambGer'], ''));
    if (codigo != app.ambiente) {
      app.toast(
        'A nota foi emitida em ${ambRotulos[codigo] ?? '?'} e o app '
        'está em ${ambRotulos[app.ambiente] ?? '?'}. Troque o '
        'ambiente em Configurações para substituí-la.',
        erro: true,
      );
      return;
    }
    late final Dialogo d;
    late final Suspensa motivo;
    late final TextEditingController just;

    void continuar() {
      final j = just.text.trim();
      final m = motivo.valor ?? '99';
      // XSD: xMotivo é opcional, mas quando presente exige 15–255 caracteres. Com motivo
      // 99 (Outros) a justificativa é obrigatória.
      if (m == '99' && j.length < 15) {
        app.toast(
          'Para o motivo 99 (Outros), descreva a justificativa (mín. 15 caracteres).',
          erro: true,
        );
        return;
      }
      if (j.isNotEmpty && j.length < 15) {
        app.toast(
          'A justificativa, quando preenchida, deve ter ao menos 15 caracteres.',
          erro: true,
        );
        return;
      }
      app.fecharDialogo();
      _iniciarSubstituicao(rec, m, j);
    }

    d = Dialogo(
      titulo: (_) =>
          textoTitulo('Substituir NFS-e nº ${_ou(rec['nNFSe'], '—')}'),
      largura: 560,
      conteudo: (_) => col(
        [
          Tx(
            'Cliente: ${_ou(rec['tomador_nome'], _ou(rec['tomador'], '—'))}',
            largura: TamanhosEmitir
                .rotuloClienteOuRecTomadorNomeOuRecTomador
                .largura,
            altura:
                TamanhosEmitir.rotuloClienteOuRecTomadorNomeOuRecTomador.altura,
            idLayout:
                'TamanhosEmitir.rotuloClienteOuRecTomadorNomeOuRecTomador',
          ),
          Tx(
            'A substituição emite uma NOTA NOVA vinculada a esta; ao ser aceita, '
            'a SEFIN cancela a nota antiga por substituição (evento e105102) e '
            'liga as duas chaves.',
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            largura: TamanhosEmitir
                .rotuloASubstituicaoEmiteUmaNOTANOVAVinculadaA
                .largura,
            altura: TamanhosEmitir
                .rotuloASubstituicaoEmiteUmaNOTANOVAVinculadaA
                .altura,
            idLayout:
                'TamanhosEmitir.rotuloASubstituicaoEmiteUmaNOTANOVAVinculadaA',
          ),
          ListaSuspensa(
            estado: motivo,
            rotulo: 'Motivo da substituição',
            largura: TamanhosEmitir.campoMotivoDaSubstituicao.largura!,
            altura: TamanhosEmitir.campoMotivoDaSubstituicao.altura,
            idLayout: 'TamanhosEmitir.campoMotivoDaSubstituicao',
          ),
          CampoTexto(
            controle: just,
            rotulo: 'Justificativa (mín. 15 caracteres)',
            variasLinhas: true,
            minLinhas: 2,
            maxLinhas: 4,
            largura: TamanhosEmitir.campoJustificativaMin15Caracteres.largura,
            maximo: 255,
            altura: TamanhosEmitir.campoJustificativaMin15Caracteres.altura,
            idLayout: 'TamanhosEmitir.campoJustificativaMin15Caracteres',
          ),
          Tx(
            'Ao continuar, você vai para a tela Emitir com o cliente desta nota '
            'carregado — corrija o que precisa e clique em Emitir NFS-e.',
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            largura:
                TamanhosEmitir.rotuloAoContinuarVoceVaiParaATelaEmitir.largura,
            altura:
                TamanhosEmitir.rotuloAoContinuarVoceVaiParaATelaEmitir.altura,
            idLayout: 'TamanhosEmitir.rotuloAoContinuarVoceVaiParaATelaEmitir',
          ),
        ],
        justa: true,
        idLayout: 'Grupo.emitir.col.1',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosEmitir.botaoCancelar.largura,
          altura: TamanhosEmitir.botaoCancelar.altura,
          idLayout: 'TamanhosEmitir.botaoCancelar',
        ),
        Botao(
          'Continuar para a emissão',
          icone: Icons.swap_horiz,
          aoClicar: continuar,
          largura: TamanhosEmitir.botaoContinuarParaAEmissao.largura,
          altura: TamanhosEmitir.botaoContinuarParaAEmissao.altura,
          idLayout: 'TamanhosEmitir.botaoContinuarParaAEmissao',
        ),
      ],
      idLayout: 'Janela.emitir.Dialogo.1',
    );
    motivo = d.suspensa(
      valor: '99',
      opcoes: [
        for (final e in substMotivos().entries)
          Opcao(e.key, '${e.key} — ${e.value}'),
      ],
    );
    just = d.texto();
    app.mostrarDialogo(d);
  }

  /// Outra tela (Pagamentos › PENDÊNCIAS) trouxe a pessoa para emitir ao cliente [doc]. A nota já
  /// começada fica como está.
  Future<void> _abrirPara(String doc) async {
    if (_ultimaLeituraTomadores != null) await _esperarTomadores();
    if (!mounted || _temRascunho || !_tomTodos.any((t) => t.$1 == doc)) return;
    ddTomador.porValorCru(doc);
    _aplicarFiltro(''); // puxa a opção selecionada para a janela
    ddTomador.por(doc);
    ddTomador.avisar();
    await _aoSelecionarTomador(doc);
  }

  Future<void> _iniciarSubstituicao(
    Map<String, dynamic> rec,
    String cMotivo,
    String xMotivo,
  ) async {
    // E0060: a SEFIN rejeita a substituta se dCompet/cTribNac/cTribMun/cLocPrestacao
    // mudarem em relação à nota original — os valores são lidos do XML dela e FORÇADOS na
    // emissão, independentemente do que estiver no cadastro.
    final chave = rec['chave'] as String;
    final prestador = app.prestador;
    var imut = <List<String>>[];
    try {
      final xml = await agora<String>('cofre.xml_por_chave', {
        'origem': 'substituir',
        'dono': prestador,
        'chave': chave,
      });
      // Local: responde na hora (no navegador, pelo servidor).
      final campos = agora<List>('emissao.subst_campos_imutaveis', {'xml': xml});
      imut = [
        for (final p in campos is Future<List> ? await campos : campos)
          [(p as List)[0] as String, p[1] as String],
      ];
    } catch (e) {
      registrar(
        'XML da NFS-e a substituir ($chave) não pôde ser lido: $e',
        nivel: 'error',
      );
      // Sem o XML da original, os campos que a SEFIN não deixa mudar (E0060) ficariam de fora:
      // primeiro a busca de novo na SEFIN, depois a substituição recomeça.
      final id = notaComXmlIlegivel(e);
      if (id != null) {
        oferecerRebusca(
          app,
          dono: app.prestador,
          notaId: id,
          rotulo: 'NFS-e nº ${rec['nNFSe'] ?? '?'}',
          aoRecuperar: () => _iniciarSubstituicao(rec, cMotivo, xMotivo),
        );
        return;
      }
      imut = [];
    }
    if (!mounted || app.prestador != prestador) return;
    final doc = soDoc((rec['tomador'] as String?) ?? '');
    subst = {
      'chave': chave,
      'nNFSe': rec['nNFSe'] ?? '',
      'cMotivo': cMotivo,
      'xMotivo': xMotivo,
      'tomador': doc,
      'imutaveis': imut,
    };
    registrar(
      'Substituição iniciada: NFS-e nº ${rec['nNFSe']} chave $chave '
      'motivo=$cMotivo (prestador=${app.prestador})',
    );
    // Filtro de grupos não pode esconder o cliente da nota: com ele ligado, a lista é relida
    // sem ele (a ida para a Emitir só relê com outro prestador).
    final tinhaFiltro = gruposSel != null;
    gruposSel = null;
    app.irPara(0); // vai para a Emitir
    if (tinhaFiltro) recarregarTomadores();
    if (_ultimaLeituraTomadores != null) await _esperarTomadores();
    bool aindaVale() => mounted && app.prestador == prestador && subst?['chave'] == chave;
    if (!aindaVale()) return;
    final nasOpcoes = _tomTodos.any((t) => t.$1 == doc);
    if (doc.isNotEmpty && nasOpcoes) {
      ddTomador.porValorCru(doc);
      _aplicarFiltro(''); // puxa a opção selecionada para a janela
      ddTomador.por(doc);
      // Os campos da nota antiga entram DEPOIS do serviço carregado (senão ele os apagaria).
      if (!await _aoSelecionarTomador(doc) || !aindaVale()) return;
      // Pré-preenche o VALOR com o da nota antiga (o resto vem do serviço cadastrado).
      final v = (rec['vServ'] as String?) ?? '';
      if (v.isNotEmpty) vServ.text = decimalBrl(v);
      // Espelha na tela os campos imutáveis da nota original (o que será emitido).
      if (imut.isNotEmpty) {
        cTribNac.por(_imutavel('cTribNac') ?? '');
        cTribMun.text = _imutavel('cTribMun') ?? '';
        cLoc.text = _imutavel('cLocPrestacao') ?? '';
      }
      _recalcular();
    } else {
      app.toast(
        'O cadastro do cliente desta nota não existe mais — selecione o '
        'cliente manualmente para emitir a substituta.',
        erro: true,
      );
    }
    if (imut.isEmpty) {
      app.toast(
        'Não foi possível ler os campos da nota original (competência/códigos '
        'de serviço). A SEFIN exige que eles NÃO mudem na substituição — '
        'confira antes de emitir.',
        erro: true,
      );
    }
    app.atualizar();
  }

  void _limparSubstSeFor(String chave) {
    if (subst != null && subst!['chave'] == chave) {
      subst = null;
      _atualizar();
    }
  }

  // ---- cliente, grupo e serviço ----------------------------------------------------- //
  void recarregarTomadores() {
    final leitura = _recarregarTomadores();
    _ultimaLeituraTomadores = leitura;
    unawaited(leitura);
  }

  /// Espera a leitura mais nova da lista de clientes.
  Future<void> _esperarTomadores() async {
    while (true) {
      final leitura = _ultimaLeituraTomadores;
      if (leitura == null) return;
      await leitura;
      if (identical(leitura, _ultimaLeituraTomadores)) return;
    }
  }

  Future<void> _recarregarTomadores() async {
    final leitura = ++_leituraTomadores;
    final p = app.prestador;
    final selAntes = gruposSel;
    var lista = <Map<String, dynamic>>[];
    var grupos = <String>[];
    var gmap = <String, String>{};
    if (p.isNotEmpty) {
      try {
        // Modo normal: tudo responde na hora e a lista sai no mesmo passo (sem espera).
        final juntas = agoraJuntas([
          agoraLista('cadastro.list_tomadores', {'prestador': p}),
          agora<List>('cadastro.list_grupos', {'prestador': p}),
          if (selAntes != null)
            agoraPares('cadastro.tomadores_grupos', {'prestador': p}),
        ]);
        final lidos = juntas is List<Object?> ? juntas : await juntas;
        lista = lidos[0] as List<Map<String, dynamic>>;
        grupos = (lidos[1] as List).cast<String>();
        if (selAntes != null) {
          gmap = {for (final (d, g) in lidos[2] as List<(String, String)>) d: g};
        }
      } catch (e) {
        if (leitura == _leituraTomadores && mounted) {
          registrar('Falha ao ler a lista de clientes: $e', nivel: 'error');
          app.toast('Não foi possível carregar a lista de clientes: $e', erro: true);
        }
        return;
      }
    }
    // Outra leitura mais nova (troca de grupo ou de prestador) manda na lista.
    if (leitura != _leituraTomadores || !mounted || app.prestador != p) return;
    _refazerGrupos(grupos);
    final sel = gruposSel;
    if (sel != null) {
      lista = [
        for (final t in lista)
          if (sel.contains(() {
            var g = gmap[soDoc(t['documento'] as String)] ?? '';
            if (g.isEmpty) g = semGrupo;
            if (!grupos.contains(g)) g = semGrupo;
            return g;
          }()))
            t,
      ];
    }
    _tomTodos = [
      for (final t in lista) clienteDaLista(t['documento'] as String, t['display'] as String),
    ];
    _aplicarFiltro('');
    final v = ddTomador.valor;
    if (v != null && lista.every((t) => t['documento'] != v)) {
      // Cliente selecionado saiu da lista (filtro de grupos/exclusão): limpa a seleção, o
      // rótulo exibido e o formulário inteiro.
      ddTomador.por(null);
      limparFormulario();
    }
    _tomCarregadoPrest = p;
    ddTomador.avisar();
    _atualizar();
  }

  /// (Re)monta as opções da lista de clientes (ver busca_cliente.dart).
  void _aplicarFiltro(String termo) => filtrarClientes(ddTomador, _tomTodos, termo);

  void _aoTextoTomador(String texto) {
    _atualizar();
    digitouCliente(ddTomador, _tomTodos, texto);
  }

  void _refazerGrupos(List<String> grupos) {
    final todas = [...grupos, semGrupo];
    var sel = gruposSel;
    if (sel != null) {
      sel = sel.intersection(
        todas.toSet(),
      ); // grupo removido/renomeado: volta a Todos
      gruposSel = sel.isEmpty ? null : sel;
    }
    final chaves = [todos, ...todas];
    if (ddGrupo.opcoes.map((o) => o.chave).join('\n') != chaves.join('\n')) {
      ddGrupo.opcoes = [
        const Opcao(todos, 'Todos'),
        for (final g in todas) Opcao(g, g),
      ];
    }
    ddGrupo.por(gruposSel?.first ?? todos);
    ddGrupo.avisar();
  }

  void _aoGrupo(String? escolha) {
    gruposSel = (escolha == null || escolha.isEmpty || escolha == todos)
        ? null
        : {escolha};
    recarregarTomadores();
  }

  /// Escolha na lista Cliente. Quem deixou o nome pela metade e escolheu o mesmo cliente só acertou o
  /// nome: o formulário (valor, descrição, vínculo) fica, como quando a pessoa apaga tudo e sai.
  Future<bool> _aoEscolherCliente(String? doc) async {
    if (_nomePelaMetade && slug != null && doc != null && doc == _tomAnterior && soDoc(doc) == tomador) {
      _cancelarTimer();
      _nomePelaMetade = false;
      registrar('Emitir: o mesmo cliente escolhido de novo; o formulário fica como estava.');
      _atualizar();
      return true;
    }
    return _aoSelecionarTomador(doc);
  }

  /// Devolve true quando o cliente e o 1º serviço dele ficaram na tela (false: a leitura
  /// falhou ou outra seleção tomou o lugar).
  Future<bool> _aoSelecionarTomador(String? doc) async {
    _cancelarTimer(); // seleção feita: aborta a restauração agendada na saída do campo
    if (doc == null || doc.isEmpty) {
      // Enter com um nome escrito que não é de nenhum cliente: não é pedido para limpar a nota.
      // A saída do campo, logo a seguir, resolve o texto que ficou (_restaurarTomador).
      if ((ddTomador.texto ?? '').trim().isNotEmpty) return false;
      limparFormulario();
      return true;
    }
    _tomAnterior = doc; // nova seleção vira o "restaurável" do próximo ciclo
    _nomePelaMetade = false;
    final selecao = ++_selecao;
    final prestador = app.prestador;
    tomador = soDoc(doc);
    void semServico() {
      servico = null;
      slug = null;
      _tribTravado = true;
      ddServico.opcoes = const [];
      ddServico.por(null);
      ddServico.avisar();
    }

    Map<String, dynamic> form;
    List<Map<String, dynamic>> infos;
    try {
      final juntas = agoraJuntas([
        agoraMapa('cadastro.get_tomador_form', {
          'prestador': prestador,
          'tomador': doc,
        }),
        agoraLista('cadastro.list_servicos', {
          'prestador': prestador,
          'tomador': doc,
        }),
      ]);
      final List<Object?> lidos;
      if (juntas is List<Object?>) {
        lidos = juntas; // modo normal: segue no mesmo passo, como sempre
      } else {
        // Até a resposta chegar (Modo Cliente), nada do cliente anterior vale: o serviço sai
        // e a expansão trava.
        semServico();
        _lendo++;
        _atualizar();
        try {
          lidos = await juntas;
        } finally {
          _lendo--;
          _atualizar();
        }
      }
      form = lidos[0] as Map<String, dynamic>;
      infos = lidos[1] as List<Map<String, dynamic>>;
    } catch (e) {
      if (selecao == _selecao && mounted) {
        // O serviço na tela é do cliente anterior: não pode ir para a nota deste.
        semServico();
        _atualizar();
        registrar('Falha ao carregar o cliente ${formatarDocumento(doc)}: $e', nivel: 'error');
        app.toast('Não foi possível carregar o cliente: $e', erro: true);
      }
      return false;
    }
    if (selecao != _selecao || !mounted || app.prestador != prestador) return false;
    xnome = (form['xNome'] as String?) ?? '';
    ddServico.opcoes = [
      for (final i in infos)
        Opcao(i['slug'] as String, _ou(i['nome'], i['slug'] as String)),
    ];
    // Auto-seleciona o 1º serviço (ou o único).
    final primeiro = infos.isEmpty ? null : infos.first['slug'] as String;
    ddServico.por(primeiro);
    ddServico.avisar();
    final carregou = await carregarServico(primeiro);
    _atualizar();
    return carregou;
  }

  void _cancelarTimer() {
    _ddTimer?.cancel();
    _ddTimer = null;
  }

  // Regras do campo do cliente:
  // - FOCO com cliente selecionado: ZERA o campo na hora (a seleção fica guardada; o
  //   formulário não é mexido). O campo vazio faz o PRÓXIMO clique abrir a lista direto.
  // - FOCO com campo vazio: não mexe em nada.
  // - ESCREVER por cima do nome: não é mais aquele cliente (ListaSuspensa.editavel). Enquanto o campo
  //   não disser o nome inteiro de um, a nota não sai, nem se salva nem se vincula nada.
  // - SAÍDA sem escolher, com ATRASO de 0,35 s (escolher um item cancela): se o que está
  //   escrito é exatamente um cliente da lista, ele é o escolhido. Com o campo vazio, volta o
  //   anterior. Com parte de um nome, ninguém adivinha: o que já está no formulário fica, e o campo
  //   continua em vermelho até a pessoa escolher; sem anterior, o texto sai.
  /// O formulário tem um cliente, mas o campo já não diz o nome dele: a pessoa procura outro.
  bool get _clienteEmAberto =>
      (tomador ?? '').isNotEmpty &&
      ddTomador.valor == null &&
      (ddTomador.texto ?? '').trim().isNotEmpty;

  /// Com o cliente em aberto, avisa e devolve true: a ação não segue com o anterior.
  bool _faltaCliente() {
    if (!_clienteEmAberto) return false;
    registrar('Emitir: ação recusada, o nome no campo Cliente não é o de um cliente inteiro.');
    app.toast('Escolha o cliente na lista.', erro: true);
    return true;
  }

  void _aoFocarTomador() {
    _cancelarTimer();
    final v = ddTomador.valor;
    if (v == null) return;
    _tomAnterior = v;
    ddTomador.porValorCru(null);
    ddTomador.texto = '';
    if (_tomTodos.length > maximoDeClientes)
      _aplicarFiltro(''); // reabre com a janela inicial
    ddTomador.avisar();
  }

  void _aoDesfocarTomador() {
    _cancelarTimer();
    if (ddTomador.valor != null) return; // já selecionou
    _ddTimer = app.agendar(
      const Duration(milliseconds: 350),
      _restaurarTomador,
    );
  }

  /// [avisar] falso: quem chamou recusa a ação e já diz o motivo (não saem dois avisos iguais).
  void _restaurarTomador({bool avisar = true}) {
    _ddTimer = null;
    if (ddTomador.valor != null) return; // uma seleção chegou nesse meio-tempo
    final escrito = (ddTomador.texto ?? '').trim();
    final exato = _clienteEscrito(escrito);
    if (exato != null && exato != _tomAnterior) {
      registrar('Emitir: cliente escolhido pelo nome escrito no campo.');
      ddTomador.porValorCru(exato);
      _aplicarFiltro(''); // garante a opção selecionada na janela atual
      ddTomador.por(exato);
      ddTomador.avisar();
      unawaited(_aoSelecionarTomador(exato));
      return;
    }
    if (exato == null && _clienteEmAberto) {
      _nomePelaMetade = true;
      registrar('Emitir: nome incompleto no campo Cliente; o cliente anterior não vale mais.');
      _atualizar();
      if (avisar) app.toastAviso('Nenhum cliente selecionado: escolha um nome da lista.');
      return;
    }
    final anterior = _tomAnterior;
    if (anterior == null || anterior.isEmpty) {
      // Não havia cliente antes: um nome solto no campo pareceria um cliente escolhido, com a
      // lista de serviços vazia.
      if (escrito.isEmpty) return;
      registrar('Emitir: texto sem cliente escolhido retirado do campo Cliente.');
      _aplicarFiltro('');
      ddTomador.texto = '';
      ddTomador.avisar();
      _atualizar();
      app.toastAviso('Nenhum cliente selecionado: escolha um nome da lista.');
      return;
    }
    _nomePelaMetade = false;
    ddTomador.porValorCru(anterior);
    _aplicarFiltro(''); // garante a opção selecionada na janela atual
    ddTomador.texto =
        _tomTodos.where((t) => t.$1 == anterior).map((t) => t.$2).firstOrNull ??
        '';
    ddTomador.avisar();
  }

  /// O documento do cliente cujo nome (ou a linha inteira da lista) é exatamente o que está
  /// escrito no campo; nulo se não houver nenhum ou se houver mais de um.
  String? _clienteEscrito(String texto) {
    final escrito = buscaCompacta(texto);
    if (escrito.isEmpty) return null;
    String? achado;
    for (final (doc, _, busca) in _tomTodos) {
      final igual = busca == escrito || busca == '$escrito${buscaCompacta(doc)}';
      if (!igual) continue;
      if (achado != null) return null;
      achado = doc;
    }
    return achado;
  }

  // ---- tributação na expansão "Mais campos" ------------------------------------------ //
  String get _pctPis => _pctZero ? _pctZeroPis : pPis.text;
  String get _pctCofins => _pctZero ? _pctZeroCofins : pCofins.text;
  String get _pctIrrf => _retZero ? _retZeroIrrf : pIrrf.text;
  String get _pctCsll => _retZero ? _retZeroCsll : pCsll.text;

  void alternarTributos() {
    if (!app.temPermissao('emitir.tributos')) {
      app.exigirPermissao('emitir.tributos', () => alternarTributos());
      return;
    }
    if (_salvandoTrib) return;
    if (_lendo > 0) {
      app.toast('Aguarde: os dados do cliente e do serviço ainda estão carregando.', erro: true);
      return;
    }
    if (_faltaCliente()) return;
    if (_tribTravado) {
      if ((tomador ?? '').isEmpty || (slug ?? '').isEmpty) {
        app.toast(
          'Selecione um cliente e um serviço para editar os dados.',
          erro: true,
        );
        return;
      }
      _tribTravado = false;
      _recalcular();
      return;
    }
    unawaited(_salvarTributos());
  }

  String? get _competencia =>
      _imutavel('dCompet') ??
      (dataCompetencia.text.trim().isEmpty
          ? null
          : dataIso(lerDataDoCampo(dataCompetencia.text)));

  /// A competência da nota (hoje, no automático) é da fase sem PIS/COFINS, de 01/03/2027 em diante?
  bool get _fase2027 => semPisCofins(_competencia ?? dataIso(relogio()));
  var _fase2027Vista = false;

  /// Passar de 28/02/2027 para 01/03/2027 (ou voltar) muda o PIS/COFINS e as retenções.
  void _acertarFase() {
    if (_fase2027Vista != _fase2027 && servico != null && _lendo == 0) _recalcular();
  }

  /// O programa ficou aberto de um dia para o outro: a competência e a emissão que estavam em
  /// "hoje" acompanham o dia novo (de 28/02 para 01/03/2027 a competência muda os tributos da nota).
  /// Data escolhida pela pessoa não muda. Devolve true quando a competência mudou.
  bool _virarODia() {
    final hoje = dataBr(relogio());
    final antes = _camposIniciais[dataCompetencia];
    if (antes == null || antes == hoje) return false;
    if (!_dataEmissaoManual) _dataEmissaoAutomatica();
    _camposIniciais[dataCompetencia] = hoje;
    if (dataCompetencia.text != antes) return false;
    dataCompetencia.text = hoje;
    _recalcularVencimento();
    registrar('O dia virou com a tela aberta: a competência passou de $antes para $hoje.');
    return true;
  }

  void _escolherCompetencia() {
    final inicial = lerDataDoCampo(dataCompetencia.text) ?? relogio();
    abrirCompetencia(app, inicial, (escolha, _) {
      dataCompetencia.text = dataBr(escolha);
      _acertarEmissaoComCompetencia(escolha);
      _recalcularVencimento();
      _atualizar();
    });
  }

  // ---- Data de emissão, Vencimento original e Vincular pagamento ------------------------ //

  /// Um servidor até a 1.1.1.2 não tem nenhum dos três.
  bool get _comPagamentos => App.pagamentosDisponiveis;

  void _dataEmissaoAutomatica() {
    _dataEmissaoManual = false;
    final hoje = dataBr(relogio());
    _camposIniciais[dataEmissao] = hoje;
    if (dataEmissao.text != hoje) dataEmissao.text = hoje;
  }

  void _usarDataEmissao(DateTime dia) {
    final hoje = DateUtils.dateOnly(relogio());
    final d = DateUtils.dateOnly(dia);
    if (d.isBefore(hoje)) {
      _dataEmissaoManual = true;
      dataEmissao.text = dataBr(d);
      registrar('Data de emissão escolhida à mão: ${dataBr(d)} (anterior a hoje).');
    } else {
      _dataEmissaoAutomatica();
      registrar('Data de emissão de volta ao automático (hoje).');
    }
    _atualizar();
  }

  /// O lápis do campo (apagado o tempo todo): abre o calendário; Salvar ou Cancelar devolvem o
  /// campo ao apagado.
  void _escolherDataEmissao() =>
      app.exigirPermissao('emitir.data_emissao', () {
        final competencia =
            DateTime.tryParse(_competencia ?? '') ??
            DateUtils.dateOnly(relogio());
        _editandoDataEmissao = true;
        _atualizar();
        abrirDataEmissao(
          app,
          lerDataDoCampo(dataEmissao.text) ?? relogio(),
          competencia,
          (dia) {
            _editandoDataEmissao = false;
            _usarDataEmissao(dia);
          },
          aoCancelar: () {
            if (!mounted) return;
            _editandoDataEmissao = false;
            _atualizar();
          },
        );
      });

  /// A competência nova passou da data de emissão escolhida: a emissão vai junto (E0015).
  void _acertarEmissaoComCompetencia(DateTime competencia) {
    if (!_dataEmissaoManual) return;
    final emissao = lerDataDoCampo(dataEmissao.text);
    if (emissao != null && !emissao.isBefore(competencia)) return;
    _usarDataEmissao(competencia);
    app.toast(
      'A data de emissão passou para ${dataBr(competencia)}: ela não pode ser anterior à '
      'competência.',
    );
  }

  /// `['dps','dhEmi','AAAA-MM-DD']` quando a data foi escolhida à mão (só a data: o núcleo põe
  /// a hora e o fuso, e o protocolo da emissão fica igual numa nova tentativa). Hoje = nada.
  List<String>? _dhEmiForcado(String? competenciaIso) {
    if (!_dataEmissaoManual || !_comPagamentos) return null;
    final d = lerDataDoCampo(dataEmissao.text);
    final hoje = DateUtils.dateOnly(relogio());
    if (d == null || d.isAfter(hoje)) {
      throw const FormatException(
        'Informe uma data de emissão válida, até a data de hoje.',
      );
    }
    if (competenciaIso != null && dataIso(d).compareTo(competenciaIso) < 0) {
      throw const FormatException(
        'A data de emissão não pode ser anterior à competência.',
      );
    }
    if (d == hoje) return null;
    return ['dps', 'dhEmi', dataIso(d)];
  }

  /// Locação de imóvel (99.03) e condomínio (99.05) levam o vencimento original na nota.
  bool get _temVencimento {
    final c = cTribNac.dd.valor ?? '';
    return c.startsWith('9903') || c.startsWith('9905');
  }

  /// Pelo vencimento do serviço como está em "Mais campos" (salvo ou não): a regra automática
  /// (dia e meses depois da competência) ou a data fixa. Não mexe no que a pessoa escolheu
  /// nesta emissão.
  void _recalcularVencimento() {
    final v = extras.vencimentoNaTela();
    _vencDosExtras = v;
    if (!_comPagamentos || _vencManual) return;
    if (servico == null || !_temVencimento) {
      vencOriginal.text = '';
      return;
    }
    var iso = '';
    if (v.automatico) {
      try {
        iso = ja<String>('cadastro.calcular_vencimento', {
          'referencia': _competencia ?? dataIso(relogio()),
          'dia': v.dia,
          'meses': v.meses,
        });
      } catch (e) {
        registrar('Vencimento automático do serviço: $e', nivel: 'warning');
      }
    } else {
      iso = _condominio ? v.condominio : v.locacao;
    }
    vencOriginal.text = iso.isEmpty ? '' : dataIsoParaBr(iso);
  }

  void _escolherVencimento() => abrirVencimento(
    app,
    lerDataDoCampo(vencOriginal.text),
    (dia) {
      vencOriginal.text = dataBr(dia);
      _vencManual = true;
      registrar('Vencimento original escolhido nesta emissão: ${dataBr(dia)}.');
      _atualizar();
    },
  );

  /// O vencimento da tela vai forçado (e a regra automática do cadastro fica de fora).
  List<List<String>> _vencimentoForcado() {
    if (!_comPagamentos || !_temVencimento) return const [];
    final d = lerDataDoCampo(vencOriginal.text);
    if (d == null) return const [];
    return [
      [
        _condominio ? 'IBSCBS.condominios' : 'IBSCBS.imovel.gLocacao',
        'dVencOrig',
        dataIso(d),
      ],
      ['gui.vencimento', 'automatico', '0'],
    ];
  }

  /// Valor líquido da nota sem o que só a SEFIN calcula, em centavos: serviço − descontos − retenções
  /// federais, como a expansão mostra. O ISS retido e o IBS/CBS vêm de [_valorAReceber].
  int _liquidoCentavos() {
    final naoRetido = (ddRet.valor ?? '0') == '0';
    final contribEfetivo = _contribZero ? _contribZeroVal : cbContrib;
    final baseRet = _baseDasRetencoes();
    var v =
        Dec.ouZero(brlDecimal(vServ.text)) -
        Dec.ouZero(brlDecimal(vDescInc.text)) -
        Dec.ouZero(brlDecimal(vDescCond.text));
    if (!naoRetido) {
      v = v - Dec.percentual(baseRet, Dec.ouZero(pIrrf.text));
      if (contribEfetivo) v = v - _contribuicoesRetidas(baseRet);
    }
    final c = v.dinheiro().v.toInt();
    return c < 0 ? 0 : c;
  }

  var _abrindoVinculo = false;

  bool get _issRetido => (ddRetIss.valor ?? '1') != '1';

  /// O que decide o valor da nota na tela. Mudou depois do vínculo, a conta dele não fecha mais.
  String get _retratoDoValor => '${_liquidoCentavos()}|$_issRetido|$_fase2027';

  /// O vínculo foi feito com outro valor: a pessoa confere de novo antes de emitir.
  bool get _vinculoVencido => _vinculo != null && _retratoDoVinculo != _retratoDoValor;

  /// O valor a receber para o Vincular pagamento. Até 28/02/2027 é o líquido da nota, menos o ISS retido
  /// (com a alíquota do município). De março em diante o IBS e a CBS somam por fora. As duas coisas o
  /// núcleo estima (leva o tempo de uma consulta). [falta] diz por que o IBS e a CBS ficaram fora da
  /// estimativa; '' = estão nela ou não se aplicam.
  Future<_ValorAReceber> _valorAReceber() async {
    final liquido = _liquidoCentavos();
    final semIss = _issRetido;
    if (!_fase2027 && !semIss) return (centavos: liquido, ibsCbs: 0, iss: 0, semIss: false, falta: '');
    try {
      final r = await chamar<Map>('emissao.total_estimado', {
        'prestador': app.prestador,
        'tomador': tomador,
        'ambiente': app.ambiente,
        'servico': slug,
        'form': coletar(),
        'extra_overrides': (await _extraSubst()) ?? const [],
      }).timeout(const Duration(seconds: 15));
      final iss = (r['iss_retido'] as num?)?.toInt() ?? 0;
      if (r['estimado'] == true) {
        return (
          centavos: (r['centavos'] as num).toInt(),
          ibsCbs: (r['ibs_cbs'] as num?)?.toInt() ?? 0,
          iss: iss,
          semIss: semIss && r['iss_descontado'] != true,
          falta: '',
        );
      }
      final sairam = iss > 0 && iss < liquido ? iss : 0;
      return (
        centavos: liquido - sairam,
        ibsCbs: 0,
        iss: sairam,
        semIss: semIss && sairam == 0,
        falta: !_fase2027 || r['sem_grupo'] == true
            ? ''
            : _ou(r['motivo'], 'Sem a estimativa do IBS e da CBS.'),
      );
    } catch (e) {
      registrar('Vincular pagamento: sem a estimativa do valor a receber ($e).');
      return (
        centavos: liquido,
        ibsCbs: 0,
        iss: 0,
        semIss: semIss,
        falta: _fase2027 ? 'Não foi possível estimar o IBS e a CBS agora.' : '',
      );
    }
  }

  void _abrirVinculo() => app.exigirPermissao('emitir.vincular_pagamento', () async {
    if (servico == null || (tomador ?? '').isEmpty || (slug ?? '').isEmpty || _abrindoVinculo) {
      return;
    }
    if (_faltaCliente()) return;
    final selecao = _selecao;
    _abrindoVinculo = true;
    if (_fase2027 || _issRetido) _atualizar();
    final retrato = _retratoDoValor;
    final _ValorAReceber valor;
    try {
      valor = await _valorAReceber();
    } finally {
      _abrindoVinculo = false;
      if (mounted) _atualizar();
    }
    final f = servico;
    // Outro cliente, serviço ou valor enquanto o núcleo estimava: a janela não abre.
    if (!mounted || selecao != _selecao || f == null || retrato != _retratoDoValor) return;
    if (valor.centavos <= 0) {
      app.toast('Informe o valor do serviço antes de vincular o pagamento.', erro: true);
      return;
    }
    abrirVincularPagamento(
      app,
      prestador: app.prestador,
      tomador: tomador!,
      tomadorNome: xnome,
      servico: slug!,
      servicoNome: _ou(f['nome'], slug!),
      valorNota: valor.centavos,
      issDescontado: valor.iss,
      ibsCbs: valor.ibsCbs,
      semIbsCbs: valor.falta,
      homologacao: app.ambiente != '1',
      issRetido: valor.semIss,
      vencimentoSugerido: dataIso(lerDataDoCampo(vencOriginal.text)),
      atual: _vinculo,
      aoConcluir: (v) {
        _vinculo = v;
        _retratoDoVinculo = retrato;
        _atualizar();
      },
    );
  });

  Widget _botaoVinculo() {
    final v = _vinculo;
    final pode =
        servico != null &&
        (tomador ?? '').isNotEmpty &&
        (slug ?? '').isNotEmpty &&
        !_clienteEmAberto &&
        !_emitindo &&
        !_abrindoVinculo &&
        !_travaUi;
    // Dica só com o botão habilitado: desabilitado, ele não reage ao mouse (regra do kit). Ele
    // fica onde o cursor descansa depois do login, e foi a dica dele que expôs o travamento de
    // 18/12/2026 (laço das tarefas de prioridade baixa com dica aberta), corrigido na raiz em
    // estrategiaDeTarefas (escala.dart).
    final vencido = _vinculoVencido;
    // Laranja: já existe pagamento vinculado. Vermelho: ele não fecha mais, e a nota não sai assim.
    final cor = v == null || !pode
        ? null
        : vencido
        ? Theme.of(context).colorScheme.error
        : corAviso;
    final botao = Botao.contorno(
      _abrindoVinculo
          ? 'Calculando o valor…'
          : v == null
          ? 'Vincular pagamento'
          : vencido
          ? 'Rever pagamento'
          : 'Vinculado · ${reais(v.valor)}',
      icone: v == null
          ? Icons.payments_outlined
          : vencido
          ? Icons.warning_amber_rounded
          : Icons.link,
      cor: cor,
      borda: cor,
      desabilitado: !pode,
      aoClicar: _abrirVinculo,
      idLayout: 'Emitir.vincularPagamento',
    );
    if (!pode) return botao;
    return comDica(
      v == null
          ? 'Opcional: registre em Pagamentos o que o cliente já pagou por esta nota e agende o resto. É só '
                'para o seu controle: por enquanto, o pagamento não sai na NFS-e.'
          : vencido
          ? 'O valor da nota mudou depois do vínculo, que fechou em ${reais(v.valor)}. Clique para '
                'conferir.'
          : 'Ao emitir: ${v.resumo} na conta "${v.conta}" de Pagamentos. Clique para alterar.',
      botao,
    );
  }

  /// "Crédito de cliente: R$ 500,00": quanto desta nota o cliente já tinha pago antes dela.
  Widget _creditoUsado(int centavos) => comDica(
    'Descontado do crédito que o cliente tem em Pagamentos. É controle seu: não é desconto, não muda o '
    'valor da nota e não vai para a NFS-e.',
    Ct(
      gradiente: fundoDourado,
      raio: BorderRadius.circular(20),
      padding: const EdgeInsets.fromLTRB(12, 6, 12, 6),
      child: lin(
        [
          Ico(Icones.credito, tamanho: 18, cor: corDourado, idLayout: 'Emitir.creditoUsado.icone'),
          Tx(
            'Crédito de cliente: ${reais(centavos)}',
            peso: FontWeight.w600,
            cor: corCredito,
            idLayout: 'Emitir.creditoUsado',
          ),
        ],
        espaco: 6,
        justa: true,
        idLayout: 'Grupo.emitir.creditoUsado',
      ),
    ),
  );

  Future<List<String>> _validar(Map<String, dynamic> form) async {
    final prestador = app.prestador;
    final exigeRtc = await agora<bool>('cadastro.rtc_required', {
      'prestador': prestador,
      'form': form,
      'ambiente': app.ambiente,
      'competencia': _competencia ?? '',
    });
    return (await agora<List>('cadastro.servico_validate', {
      'form': form,
      'prestador': prestador,
      'require_rtc': exigeRtc,
    })).cast<String>();
  }

  Future<void> _salvarTributos() async {
    if (_salvandoTrib) return;
    final selecao = _selecao;
    final prestador = app.prestador;
    final tom = tomador;
    final serv = slug;
    Map<String, dynamic> form;
    try {
      form = coletar();
    } catch (e) {
      app.toast('Não foi possível salvar os dados: $e', erro: true);
      return;
    }
    final faltas = parcelasIncompletas(form);
    if (faltas.isNotEmpty) {
      extras.mostrarIncompleta(faltas);
      return;
    }
    // Os campos travam enquanto a gravação anda: o que for gravado é o que está na tela.
    _salvandoTrib = true;
    _tribTravado = true;
    _recalcular();
    var salvou = false;
    try {
      final erros = await _validar(form);
      if (erros.isNotEmpty) {
        app.toast('Corrija: ${erros.join('; ')}', erro: true);
        return;
      }
      await agora<Object?>('cadastro.save_servico', {
        'origem': 'emitir',
        'prestador': prestador,
        'tomador': tom,
        'servico': serv,
        'form': form,
      });
      salvou = true;
    } catch (e) {
      app.toast('Não foi possível salvar os dados: $e', erro: true);
      return;
    } finally {
      _salvandoTrib = false;
      // Sem gravar, a edição continua aberta com o que foi digitado.
      if (!salvou && mounted && selecao == _selecao) _tribTravado = false;
      if (mounted) _recalcular();
    }
    app.toast('Dados salvos no serviço.');
    if (!mounted || selecao != _selecao) return;
    servico = form;
    _recalcularVencimento(); // o vencimento do cadastro pode ter mudado
    _atualizar();
  }

  /// Esc com os tributos em edição: descarta o que não foi salvo e re-trava (a expansão
  /// continua aberta). True se havia edição aberta.
  bool cancelarTributos() {
    if (_tribTravado || _salvandoTrib) return false;
    _tribTravado = true;
    unawaited(_descartarTributos());
    return true;
  }

  Future<void> _descartarTributos() async {
    final descricao = xDesc.text;
    final valor = vServ.text;
    final descontos = (vDescInc.text, vDescCond.text, cbRetAbate);
    if (!await carregarServico(slug)) return;
    xDesc.text = descricao;
    vServ.text = valor;
    vDescInc.text = descontos.$1;
    vDescCond.text = descontos.$2;
    cbRetAbate = descontos.$3;
    _recalcular();
  }

  void _classes(String cst, [String escolhida = '']) {
    final ops = cst.isEmpty ? const <Opcao>[] : _opcoesRtc('catalogo.class_options', {'cst': cst});
    final lista = _filtradas(ops, 'cclasstrib');
    // A classificação em uso só fica se é do mesmo CST (trocar o CST limpa a escolha).
    final doCst = escolhida.startsWith(cst) && cst.isNotEmpty;
    rtcClasse.opcoes = doCst && !ops.any((o) => o.chave == escolhida)
        ? comCodigoEmUso(lista, escolhida)
        : lista;
    rtcClasse.por(rtcClasse.opcoes.any((o) => o.chave == escolhida) ? escolhida : null);
    rtcClasse.avisar();
    _recalcularAvisosTributos();
  }

  static String _brl(Dec d) => decimalBrl(d.fixo2());

  /// Recalcula os R$ da expansão e aplica o que o CST e a retenção travam.
  void _recalcular() {
    _agendarRedutor();
    final cst = ddCst.valor ?? '01';
    final ret = ddRet.valor ?? '0';
    final fase2027 = _fase2027Vista = _fase2027;
    // Sem apuração própria: o CST 00 ou a competência de 01/03/2027 em diante.
    final semCalc = cst == '00' || fase2027;
    final naoRetido = ret == '0';
    // Até 2026 o CST 00 desmarca a caixa das contribuições; depois, ela é só da CSLL.
    final contribTravada = naoRetido || (cst == '00' && !fase2027);
    if (naoRetido && !_retZero) {
      _retZero = true;
      _retZeroIrrf = pIrrf.text;
      _retZeroCsll = pCsll.text;
      pIrrf.text = '0,00';
      pCsll.text = '0,00';
    } else if (!naoRetido && _retZero) {
      pIrrf.text = _retZeroIrrf;
      pCsll.text = _retZeroCsll;
      _retZero = false;
    }
    // Sem apuração <-> tributado: zera/restaura a EXIBIÇÃO dos percentuais de PIS/COFINS.
    if (semCalc && !_pctZero) {
      _pctZero = true;
      _pctZeroPis = pPis.text;
      _pctZeroCofins = pCofins.text;
      pPis.text = '0,00';
      pCofins.text = '0,00';
    } else if (!semCalc && _pctZero) {
      pPis.text = _pctZeroPis;
      pCofins.text = _pctZeroCofins;
      _pctZero = false;
    }
    // CST=00 <-> tributado: desmarca/restaura a EXIBIÇÃO do checkbox de contribuições.
    if (contribTravada && !_contribZero) {
      _contribZero = true;
      _contribZeroVal = cbContrib;
      cbContrib = false;
    } else if (!contribTravada && _contribZero) {
      cbContrib = _contribZeroVal;
      _contribZero = false;
    }
    // O EFETIVO, não o que está na tela: com CST=00 o checkbox é desmarcado só para
    // exibição, mas a retenção gravada no cadastro continua devida e é transmitida.
    final contribEfetivo = _contribZero ? _contribZeroVal : cbContrib;
    final semContrib = !contribEfetivo;
    // Base do PIS/COFINS próprio: o valor do serviço menos o desconto INCONDICIONADO (o núcleo
    // calcula igual; o condicionado não reduz base). As retenções têm a base delas.
    final base = _baseDosTributos();
    final baseRet = _baseDasRetencoes();
    final vpis = Dec.percentual(base, Dec.ouZero(_pctPis));
    final vcofins = Dec.percentual(base, Dec.ouZero(_pctCofins));
    final vcsll = Dec.percentual(baseRet, Dec.ouZero(pCsll.text));
    final virrf = Dec.percentual(baseRet, Dec.ouZero(pIrrf.text));
    final contrib = _contribuicoesRetidas(baseRet);
    final zero = decimalBrl('0.00');
    lBase.text = semCalc ? zero : _brl(base);
    lPis.text = semCalc ? zero : _brl(vpis);
    lCofins.text = semCalc ? zero : _brl(vcofins);
    lIrrf.text = naoRetido ? zero : _brl(virrf);
    lCsll.text = (naoRetido || semContrib || !_retidas.csll) ? zero : _brl(vcsll);
    lContrib.text = (naoRetido || semContrib) ? zero : _brl(contrib);
    final irrfZerado = !naoRetido && baseRet.positivo && !virrf.positivo;
    final contribZerada = !naoRetido && !semContrib && baseRet.positivo && !contrib.positivo;
    _avisoRetencaoZerada = irrfZerado && contribZerada
        ? 'IRRF e contribuições sociais de R\$ 0,00 não vão na nota: a SEFIN não aceita retenção zerada.'
        : irrfZerado
        ? 'IRRF de R\$ 0,00 não vai na nota: a SEFIN não aceita retenção zerada.'
        : contribZerada
        ? 'Contribuições sociais de R\$ 0,00 não vão na nota: a SEFIN não aceita retenção zerada.'
        : null;
    _dicaContrib = (cst == '00' && !fase2027 && _contribZero && _contribZeroVal)
        ? 'CST 00 não apura PIS/COFINS, mas a retenção gravada no cadastro do serviço '
              'CONTINUA devida e é transmitida na nota.'
        : null;
    lFed.text = _brl(Dec.percentual(base, Dec.ouZero(pFed.text)));
    lEst.text = _brl(Dec.percentual(base, Dec.ouZero(pEst.text)));
    lMun.text = _brl(Dec.percentual(base, Dec.ouZero(pMun.text)));
    // Catálogos: lista inteira só com os tributos em edição.
    for (final c in [cTribNac, cNbs]) {
      if (_tribTravado ? c.enxugar() : c.encher()) c.dd.avisar();
    }
    _atualizar();
  }

  Dec _baseDosTributos() =>
      Dec.ouZero(brlDecimal(vServ.text)) -
      Dec.ouZero(brlDecimal(vDescInc.text));

  bool get _temDescontoIncondicionado =>
      Dec.ouZero(brlDecimal(vDescInc.text)).positivo;

  /// Base das retenções (IRRF e CSLL/PIS/COFINS): a mesma do PIS/COFINS, ou o valor cheio do
  /// serviço quando a caixa está desmarcada numa nota com desconto incondicionado.
  Dec _baseDasRetencoes() => (cbRetAbate || !_temDescontoIncondicionado)
      ? _baseDosTributos()
      : Dec.ouZero(brlDecimal(vServ.text));

  /// O que o tipo de retenção escolhido retém nesta competência.
  ({bool pis, bool cofins, bool csll}) get _retidas =>
      retidasNaFonte(ddRet.valor ?? '0', fase2027: _fase2027);

  /// As contribuições retidas (PIS, COFINS e CSLL, conforme o tipo; só a CSLL de 01/03/2027 em diante),
  /// cada uma arredondada antes de somar (como o núcleo).
  Dec _contribuicoesRetidas(Dec base) {
    final r = _retidas;
    var v = Dec.zero;
    if (r.pis) v = v + Dec.percentual(base, Dec.ouZero(_pctPis));
    if (r.cofins) v = v + Dec.percentual(base, Dec.ouZero(_pctCofins));
    if (r.csll) v = v + Dec.percentual(base, Dec.ouZero(pCsll.text));
    return v.dinheiro();
  }

  /// Condomínio: o valor da nota e os descontos são as somas das cobranças e dos descontos
  /// lançados no cadastro do cliente — aqui só se vê.
  bool get _condominio => (cTribNac.dd.valor ?? '').startsWith('9905');
  bool get _imovel => (cTribNac.dd.valor ?? '').startsWith('9903');
  bool get _bemMovel => (cTribNac.dd.valor ?? '') == '990401';

  /// Operações 99.xx (locação, cessão, condomínio) não têm ISSQN: a SEFIN só aceita
  /// "4 - Não Incidência" sem retenção (E0532/E0580). A tela usa e trava esse par.
  bool get _semIssqn => (cTribNac.dd.valor ?? '').startsWith('99');

  var _issDaOperacao99 = false;

  void _acertarIssqnDoCodigo() {
    if (_semIssqn) {
      ddIss.por('4');
      ddRetIss.por('1');
      _issDaOperacao99 = true;
    } else if (_issDaOperacao99) {
      // Saiu de um 99.xx: volta ao padrão em vez de deixar "Não Incidência" escolhido sozinho.
      ddIss.por(issOpcoes.first.$1);
      ddRetIss.por(retIssOpcoes.first.$1);
      _issDaOperacao99 = false;
    }
  }

  /// Carrega o serviço escolhido no corpo da emissão (a expansão volta TRAVADA). Devolve true
  /// quando o serviço ficou na tela (false: a leitura falhou ou outra seleção tomou o lugar).
  Future<bool> carregarServico(String? novo) async {
    if (subst == null) _virarODia();
    final selecao = ++_selecao;
    slug = novo;
    _tribTravado = true;
    _pctZero = false;
    _contribZero = false;
    _retZero = false;
    if (novo == null || novo.isEmpty || (tomador ?? '').isEmpty) {
      servico = null;
      _tribGlob = {};
      for (final c in [
        xDesc,
        vServ,
        vDescInc,
        vDescCond,
        cLoc,
        cTribMun,
        destDoc,
        destNome,
        destMun,
        destCep,
        destLgr,
        destNro,
        destCpl,
        destBairro,
        pPis,
        pCofins,
        pIrrf,
        pCsll,
        pFed,
        pEst,
        pMun,
      ]) {
        c.text = '';
      }
      cTribNac.por('');
      cNbs.por('');
      ddCst.por(cstOpcoes.first.$1);
      ddRet.por(retOpcoes.first.$1);
      ddIss.por(issOpcoes.first.$1);
      ddRetIss.por(retIssOpcoes.first.$1);
      _issDaOperacao99 = false;
      rtcPlataformaDigital = false;
      rtcIndDest.por(null);
      rtcIndOp.por(null);
      rtcCst.por(null);
      destTipo.por('CNPJ');
      _classes('');
      cbContrib = true;
      cbRetAbate = true;
      _semProcuradores();
      _vinculo = null;
      _vencManual = false;
      vencOriginal.text = '';
      extras.carregar(const {});
      _compat = const {};
      cNbs.limitar(const {});
      _mostrarTodosTributos = false;
      _avisosTributos = const [];
      _avisarListas();
      _recalcular();
      return true;
    }
    final prestador = app.prestador;
    final tom = tomador;
    Map<String, dynamic> f;
    Map<String, String> glob;
    (List<Map<String, dynamic>>, bool) procuradores;
    try {
      final juntas = agoraJuntas([
        agoraMapa('cadastro.get_servico', {
          'prestador': prestador,
          'tomador': tom,
          'servico': novo,
        }),
        prestador.isEmpty
            ? const <(String, String)>[]
            : agoraPares('cadastro.read_tributos', {'prestador': prestador}),
        _lerProcuradores(prestador),
      ]);
      final List<Object?> lidos;
      if (juntas is List<Object?>) {
        lidos = juntas; // modo normal: segue no mesmo passo, como sempre
      } else {
        // Até a resposta chegar (Modo Cliente), o serviço anterior não vale (Emitir e
        // Salvar esperam).
        servico = null;
        _lendo++;
        _atualizar();
        try {
          lidos = await juntas;
        } finally {
          _lendo--;
          _atualizar();
        }
      }
      f = lidos[0] as Map<String, dynamic>;
      glob = {for (final (k, v) in lidos[1] as List<(String, String)>) k: v};
      procuradores = lidos[2] as (List<Map<String, dynamic>>, bool);
    } catch (e) {
      if (selecao == _selecao && mounted) {
        servico = null; // o da tela era de outra escolha: não vai para a nota
        _atualizar();
        registrar('Falha ao carregar o serviço $novo: $e', nivel: 'error');
        app.toast('Não foi possível carregar o serviço: $e', erro: true);
      }
      return false;
    }
    if (selecao != _selecao || !mounted || app.prestador != prestador || tomador != tom) {
      return false;
    }
    servico = f;
    String s(String k) => (f[k] as String?) ?? '';
    _tribGlob = glob;
    // o que vai ser emitido (a limpeza da descrição é local: responde na hora)
    xDesc.text = ja<String>('texto.limpar_descricao', {
      'valor': s('xDescServ'),
    });
    vServ.text = decimalBrl(s('vServ'));
    vDescInc.text = decimalBrl(s('vDescIncond'));
    vDescCond.text = decimalBrl(s('vDescCond'));
    cTribNac.por(s('cTribNac'));
    cNbs.por(s('cNBS'));
    cLoc.text = s('cLocPrestacao');
    cTribMun.text = s('cTribMun');
    ddCst.por(s('pis_CST'));
    ddRet.por(s('tpRetPisCofins'));
    ddIss.por(s('tribISSQN'));
    ddRetIss.por(s('tpRetISSQN'));
    _issDaOperacao99 = false;
    if (_semIssqn) _acertarIssqnDoCodigo(); // serviço 99.xx salvo com outro ISSQN
    rtcPlataformaDigital = f['rtc_plataforma_digital'] == true;
    rtcIndDest.por(s('rtc_indDest'));
    rtcIndOp.por(s('rtc_cIndOp'));
    rtcCst.por(s('rtc_CST'));
    rtcClasse.porValorCru(s('rtc_cClassTrib'));
    // Uma escolha salva fora do Anexo VIII continua visível (como no cadastro do serviço).
    _atualizarCompatibilidade();
    _mostrarTodosTributos =
        _foraDoAnexo('indop', s('rtc_cIndOp')) ||
        _foraDoAnexo('csts', s('rtc_CST')) ||
        _foraDoAnexo('cclasstrib', s('rtc_cClassTrib'));
    _tabelasVistas = '';
    _atualizarTabelasRtc();
    destTipo.por(s('dest_tipo').isEmpty ? 'CNPJ' : s('dest_tipo'));
    destDoc.text = s('dest_documento');
    destNome.text = s('dest_xNome');
    destMun.text = s('dest_cMun');
    destCep.text = s('dest_CEP');
    destLgr.text = s('dest_xLgr');
    destNro.text = s('dest_nro');
    destCpl.text = s('dest_xCpl');
    destBairro.text = s('dest_xBairro');
    cbContrib =
        (s('incluir_contrib').isEmpty ? '1' : s('incluir_contrib')).trim() !=
        '0';
    cbRetAbate = s('ret_abate_desconto').trim() != '0';
    extras.carregar(f);
    _aplicarProcuradores(s('cert_procurador'), procuradores.$1, procuradores.$2);
    // Percentuais exibidos SEMPRE com vírgula (mesmo que a configuração use ponto).
    String pct(String sobra, String herdado) => pctVirgula(
      s(sobra).trim().isEmpty ? (glob[herdado] ?? '') : s(sobra).trim(),
    );
    pPis.text = pct('ov_pAliqPis', 'pAliqPis');
    pCofins.text = pct('ov_pAliqCofins', 'pAliqCofins');
    pIrrf.text = pct('ov_pIRRF', 'irrf');
    pCsll.text = pct('ov_pCSLL', 'csll');
    pFed.text = pct('ov_pTotTribFed', 'pTotTribFed');
    pEst.text = pct('ov_pTotTribEst', 'pTotTribEst');
    pMun.text = pct('ov_pTotTribMun', 'pTotTribMun');
    _vinculo = null; // outro serviço: o vínculo era do anterior
    _vencManual = false;
    _recalcularVencimento();
    _avisarListas();
    _recalcular();
    return true;
  }

  /// Os procuradores do prestador e se ele tem certificado próprio (na hora no modo normal).
  static FutureOr<(List<Map<String, dynamic>>, bool)> _lerProcuradores(
    String prestador,
  ) {
    if (prestador.isEmpty) return (const <Map<String, dynamic>>[], true);
    (List<Map<String, dynamic>>, bool) montar(List<Object?> lidos) =>
        (lidos[0] as List<Map<String, dynamic>>, (lidos[1] as String).isNotEmpty);
    final juntas = agoraJuntas([
      agoraLista('cadastro.procuradores_info', {'prestador': prestador}),
      agora<String>('cadastro.cert_proprio', {'prestador': prestador}),
    ]);
    return juntas is List<Object?> ? montar(juntas) : juntas.then(montar);
  }

  void _semProcuradores() {
    _procuradorSumiu = '';
    _procuradores = const [];
    _procuradoresInfo = const [];
    _temCertProprio = true;
    cbProcurador = false;
    ddProcurador.opcoes = const [];
    ddProcurador.por(null);
  }

  /// Aplica os procuradores lidos e a escolha guardada no serviço.
  void _aplicarProcuradores(
    String guardado,
    List<Map<String, dynamic>> infos,
    bool temCertProprio,
  ) {
    _procuradorSumiu = '';
    if (app.prestador.isEmpty || servico == null) {
      _semProcuradores();
      return;
    }
    _procuradoresInfo = infos;
    _procuradores = [
      for (final i in infos)
        Opcao(i['documento'] as String, _rotuloProcurador(i)),
    ];
    _temCertProprio = temCertProprio;
    final docs = [for (final o in _procuradores) o.chave];
    final doc = soDoc(guardado);
    final existe = docs.contains(doc);
    if (doc.isNotEmpty && !existe) {
      _procuradorSumiu =
          'O procurador ${formatarDocumento(doc)} escolhido antes neste serviço não '
          'está mais cadastrado. Confira quem assina antes de emitir.';
    }
    ddProcurador.opcoes = _procuradores;
    ddProcurador.por(existe ? doc : (docs.isEmpty ? null : docs.first));
    // Sem certificado próprio, quem assina é sempre um procurador.
    cbProcurador = _procuradores.isNotEmpty && (!_temCertProprio || existe);
    ddProcurador.avisar();
  }

  /// Quem assina agora ('' = o certificado próprio).
  String get _assinanteAtual => cbProcurador ? (ddProcurador.valor ?? '') : '';

  void _aoMudarCertificados() => _conferencia = _conferirCertificados();

  /// Confere de novo os certificados do prestador (podem ter sido excluídos ou importados
  /// depois que o serviço foi aberto) mantendo a escolha atual, se ela ainda existir.
  /// Devolve true se quem assina mudou, e null se a leitura falhou.
  Future<bool?> _conferirCertificados() async {
    if (servico == null) return false;
    final selecao = _selecao;
    final prestador = app.prestador;
    (List<Map<String, dynamic>>, bool) lidos;
    try {
      final lido = _lerProcuradores(prestador);
      lidos = lido is Future<(List<Map<String, dynamic>>, bool)> ? await lido : lido;
    } catch (e) {
      registrar('Falha ao conferir os procuradores do prestador: $e', nivel: 'warning');
      return null;
    }
    // Outra seleção ou outro prestador: a leitura do serviço novo já traz os procuradores.
    if (selecao != _selecao || !mounted || servico == null || app.prestador != prestador) {
      return false;
    }
    final antes = _assinanteAtual;
    _aplicarProcuradores(antes, lidos.$1, lidos.$2);
    final mudou = _assinanteAtual != antes;
    redesenhar();
    return mudou;
  }

  String _rotuloProcurador(Map<String, dynamic> i) {
    final doc = formatarDocumento((i['documento'] as String?) ?? '');
    final titular = (i['titular'] as String?) ?? '';
    final dias = (i['dias_restantes'] as num?)?.toInt();
    final vencido = dias != null && dias < 0 ? ' — VENCIDO' : '';
    final nome = titular.isEmpty ? doc : '$titular ($doc)';
    return '$nome$vencido';
  }

  /// Rótulo de quem assina a nota, para a confirmação ('' = o certificado próprio).
  String get _assinaComo {
    if (!cbProcurador) return '';
    final doc = ddProcurador.valor ?? '';
    for (final o in _procuradores) {
      if (o.chave == doc) return o.texto;
    }
    return formatarDocumento(doc);
  }

  /// "Assinar com certificado de procurador", acima dos botões de pré-visualizar e emitir.
  /// Com mais de um procurador, marcar abre a escolha; o escolhido aparece ao lado, com
  /// "Trocar…".
  Widget _linhaProcurador() {
    final varios = _procuradores.length > 1;
    return lin(
      [
        Marcar(
          valor: cbProcurador,
          rotulo: 'Assinar com certificado de procurador',
          compacto: true,
          desabilitado: !_temCertProprio || _emitindo,
          dica: _temCertProprio
              ? 'A nota sai com os dados do prestador; o certificado do procurador só '
                    'assina e transmite (a SEFIN confere a procuração). A escolha fica '
                    'salva neste serviço ao emitir.'
              : 'Este prestador não tem certificado próprio: as notas são assinadas '
                    'pelo procurador.',
          aoMudar: (v) {
            if (v == true && varios) {
              _escolherProcurador();
              return;
            }
            if (!app.temPermissao('emitir.procurador')) {
              app.exigirPermissao('emitir.procurador', () {
                cbProcurador = v == true;
                _atualizar();
              });
              return;
            }
            cbProcurador = v == true;
            if (cbProcurador) _procuradorSumiu = '';
            _atualizar();
          },
          idLayout: 'TamanhosEmitir.marcarAssinarProcurador',
        ),
        if (cbProcurador && _procuradores.isNotEmpty)
          Tx(
            varios ? _assinaComo : _procuradores.first.texto,
            tam: Letra.apoio,
            peso: FontWeight.w600,
            cor: Colors.grey.shade800,
            largura: TamanhosEmitir.rotuloProcuradorUnico.largura,
            altura: TamanhosEmitir.rotuloProcuradorUnico.altura,
            idLayout: 'TamanhosEmitir.rotuloProcuradorUnico',
          ),
        if (cbProcurador && varios)
          Botao.texto(
            'Trocar…',
            icone: Icons.swap_horiz,
            desabilitado: _emitindo,
            aoClicar: _escolherProcurador,
            largura: TamanhosEmitir.botaoTrocarProcurador.largura,
            altura: TamanhosEmitir.botaoTrocarProcurador.altura,
            idLayout: 'TamanhosEmitir.botaoTrocarProcurador',
          ),
        if (_procuradorSumiu.isNotEmpty)
          Tx(
            _procuradorSumiu,
            tam: Letra.apoio,
            cor: Colors.orange.shade800,
            largura: TamanhosEmitir.rotuloProcuradorSumiu.largura,
            altura: TamanhosEmitir.rotuloProcuradorSumiu.altura,
            idLayout: 'TamanhosEmitir.rotuloProcuradorSumiu',
          ),
      ],
      espaco: Medida.espacoEntreCampos,
      quebra: true,
      idLayout: 'Grupo.emitir.lin.procurador',
    );
  }

  /// Janela "Qual procurador assina?": um cartão por procurador; clicar escolhe e fecha.
  /// Fechar sem escolher deixa como estava.
  void _escolherProcurador() {
    if (!app.temPermissao('emitir.procurador')) {
      app.exigirPermissao('emitir.procurador', _escolherProcurador);
      return;
    }
    if (_emitindo) return;
    late final Dialogo d;
    final atual = cbProcurador ? (ddProcurador.valor ?? '') : '';

    void escolher(String doc) {
      ddProcurador.por(doc);
      cbProcurador = true;
      _procuradorSumiu = '';
      app.fecharEsta(d);
      _atualizar();
    }

    Widget item(BuildContext context, Map<String, dynamic> i) {
      final esquema = Theme.of(context).colorScheme;
      final doc = (i['documento'] as String?) ?? '';
      final titular = (i['titular'] as String?) ?? '';
      final dias = (i['dias_restantes'] as num?)?.toInt();
      // Data local: o núcleo manda a validade em UTC.
      final venc = diaBr(DateTime.tryParse('${i['not_after'] ?? ''}')?.toLocal());
      final vencido = dias != null && dias < 0;
      final escolhido = doc == atual;
      final validade = venc.isEmpty
          ? ''
          : vencido
          ? 'VENCIDO em $venc'
          : 'válido até $venc';
      return Material(
        color: escolhido
            ? esquema.primary.withValues(alpha: 0.08)
            : Colors.transparent,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(10),
          side: BorderSide(
            color: escolhido ? esquema.primary : esquema.outlineVariant,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: () => escolher(doc),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(14, 10, 14, 10),
            child: Row(
              children: [
                Icon(
                  doc.length == 11 ? Icons.person_outline : Icons.business,
                  color: esquema.primary,
                  size: 20,
                ),
                const SizedBox(width: Medida.espacoEntreCampos),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Tx(titular.isEmpty ? formatarDocumento(doc) : titular, tema: (_) => const TextStyle(
                          fontSize: Letra.texto,
                          fontWeight: FontWeight.w700,
                        ), idLayout: 'Texto.emitir.texto1454'),
                      const SizedBox(height: 2),
                      Tx([
                          '${doc.length == 11 ? 'CPF' : 'CNPJ'} ${formatarDocumento(doc)}',
                          if (validade.isNotEmpty) validade,
                        ].join(' · '), tema: (_) => TextStyle(
                          fontSize: Letra.apoio,
                          color: vencido
                              ? Colors.red.shade700
                              : esquema.onSurfaceVariant,
                        ), idLayout: 'Texto.emitir.texto1462'),
                    ],
                  ),
                ),
                if (escolhido)
                  Icon(Icons.check_circle, color: esquema.primary, size: 20),
              ],
            ),
          ),
        ),
      );
    }

    d = Dialogo(
      titulo: (_) => app.tituloComX('Qual procurador assina?'),
      largura: 520,
      conteudo: (context) => Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final (n, i) in _procuradoresInfo.indexed) ...[
            if (n > 0) const SizedBox(height: 8),
            item(context, i),
          ],
        ],
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosEmitir.botaoCancelarProcurador.largura,
          altura: TamanhosEmitir.botaoCancelarProcurador.altura,
          idLayout: 'TamanhosEmitir.botaoCancelarProcurador',
        ),
      ],
      idLayout: 'Janela.emitir.Dialogo.procurador',
    );
    app.mostrarDialogo(d);
  }

  void _avisarListas() {
    for (final d in [
      cTribNac.dd,
      cNbs.dd,
      ddCst,
      ddRet,
      ddIss,
      ddRetIss,
      rtcIndDest,
      rtcIndOp,
      rtcCst,
      destTipo,
    ]) {
      d.avisar();
    }
  }

  final _camposIniciais = <TextEditingController, String>{};
  List<TextEditingController> get _camposRascunho => [
    dataCompetencia,
    dataEmissao,
    xDesc,
    vServ,
    vDescInc,
    vDescCond,
    cLoc,
    cTribMun,
    destDoc,
    destNome,
    destMun,
    destCep,
    destLgr,
    destNro,
    destCpl,
    destBairro,
    pPis,
    pCofins,
    pIrrf,
    pCsll,
    pFed,
    pEst,
    pMun,
  ];
  bool get _temRascunho =>
      (tomador ?? '').isNotEmpty ||
      (ddTomador.texto ?? '').trim().isNotEmpty ||
      (ddGrupo.valor ?? todos) != todos ||
      gruposSel != null ||
      (slug ?? '').isNotEmpty ||
      subst != null ||
      _vinculo != null ||
      _camposRascunho.any(
        (c) => c.text.trim() != (_camposIniciais[c] ?? '').trim(),
      ) ||
      ddCst.valor != cstOpcoes.first.$1 ||
      ddRet.valor != retOpcoes.first.$1 ||
      ddIss.valor != issOpcoes.first.$1 ||
      ddRetIss.valor != retIssOpcoes.first.$1 ||
      rtcCst.valor != null ||
      rtcIndOp.valor != null ||
      rtcClasse.valor != null;

  void _cancelarEmissao() {
    if (!app.temPermissao('emitir.rascunho')) {
      app.exigirPermissao('emitir.rascunho', () => _cancelarEmissao());
      return;
    }
    if (_emitindo || _travaUi || app.ocupado) return;
    _limparTela();
  }

  /// Volta a tela ao começo: sem cliente, serviço, substituição, filtro de grupo nem a
  /// expansão aberta ("Cancelar emissão" e depois de uma emissão concluída).
  void _limparTela() {
    FocusManager.instance.primaryFocus?.unfocus();
    subst = null;
    gruposSel = null;
    limparFormulario();
    ddTomador.ciclo++; // invalida restaurações de foco pendentes
    ddTomador.por(null);
    ddTomador.texto = '';
    _aplicarFiltro('');
    ddTomador.avisar();
    ddGrupo.por(todos);
    ddGrupo.avisar();
    // Fecha de verdade: só a marca deixava o painel aberto com o rodapé de painel fechado.
    _tribAberto = false;
    _expansao.collapse();
    recarregarTomadores();
    _atualizar();
  }

  void limparFormulario() {
    final hoje = dataBr(relogio());
    _camposIniciais[dataCompetencia] = hoje;
    if (dataCompetencia.text != hoje) dataCompetencia.text = hoje;
    _dataEmissaoAutomatica();
    _vinculo = null;
    servico = null;
    tomador = null;
    slug = null;
    xnome = '';
    _cancelarTimer(); // nada pendente de restaurar no campo de cliente
    _tomAnterior = null;
    ddServico.opcoes = const [];
    ddServico.por(null);
    ddServico.avisar();
    unawaited(carregarServico(null)); // limpa corpo + expansão e re-trava (na hora)
  }

  /// O serviço como será emitido (o do cadastro com o que está na tela por cima).
  Map<String, dynamic> coletar() {
    final base = servico;
    if (base == null || (tomador ?? '').isEmpty || (slug ?? '').isEmpty) {
      throw ErroNucleo(
        'ValueError',
        'Selecione um cliente e um serviço antes de emitir.',
      );
    }
    final pendentes = naoSelecionadas([
      (cTribNac.dd, 'Código de Tributação Nacional'),
      (cNbs.dd, 'Item da NBS'),
      (ddCst, 'Situação tributária do PIS/COFINS (CST)'),
      (ddRet, 'Tipo de retenção do PIS/COFINS/CSLL'),
      (ddIss, 'Tributação do ISSQN'),
      (ddRetIss, 'Retenção do ISSQN'),
      (rtcIndDest, 'Destinatário é o próprio adquirente?'),
      (rtcIndOp, 'Indicador da operação (cIndOp)'),
      (rtcCst, 'Situação tributária do IBS/CBS (CST)'),
      (rtcClasse, 'Classificação tributária do IBS/CBS'),
      if (rtcIndDest.valor == '1') (destTipo, 'Tipo do destinatário'),
    ]);
    if (pendentes.isNotEmpty) {
      throw ErroNucleo(
        'ValueError',
        'Selecione uma opção da lista em: ${pendentes.join(', ')}',
      );
    }
    final f = Map<String, dynamic>.of(base);
    f['xDescServ'] = xDesc.text;
    f['vServ'] = brlDecimal(vServ.text);
    f['vDescIncond'] = brlDecimal(vDescInc.text);
    f['vDescCond'] = brlDecimal(vDescCond.text);
    f['cert_procurador'] = cbProcurador ? (ddProcurador.valor ?? '') : '';
    f['cTribNac'] = cTribNac.dd.valor ?? '';
    f['cNBS'] = cNbs.dd.valor ?? '';
    f['cLocPrestacao'] = cLoc.text;
    f['cTribMun'] = cTribMun.text;
    f['tribISSQN'] = ddIss.valor ?? '';
    f['tpRetISSQN'] = ddRetIss.valor ?? '';
    f['rtc_plataforma_digital'] = rtcPlataformaDigital;
    f['rtc_indDest'] = rtcIndDest.valor ?? '';
    f['rtc_cIndOp'] = rtcIndOp.valor ?? '';
    f['rtc_CST'] = rtcCst.valor ?? '';
    f['rtc_cClassTrib'] = rtcClasse.valor ?? '';
    f['dest_tipo'] = destTipo.valor ?? 'CNPJ';
    f['dest_documento'] = destDoc.text;
    f['dest_xNome'] = destNome.text;
    f['dest_cMun'] = destMun.text;
    f['dest_CEP'] = destCep.text;
    f['dest_xLgr'] = destLgr.text;
    f['dest_nro'] = destNro.text;
    f['dest_xCpl'] = destCpl.text;
    f['dest_xBairro'] = destBairro.text;
    f['pis_CST'] = ddCst.valor ?? '';
    f['tpRetPisCofins'] = ddRet.valor ?? '';
    f['incluir_contrib'] = (_contribZero ? _contribZeroVal : cbContrib)
        ? '1'
        : '0';
    f['ret_abate_desconto'] = cbRetAbate ? '1' : '0';
    extras.gravar(f);
    f['ov_pAliqPis'] = sobraPercentual(_pctPis, _tribGlob['pAliqPis']);
    f['ov_pAliqCofins'] = sobraPercentual(_pctCofins, _tribGlob['pAliqCofins']);
    f['ov_pIRRF'] = sobraPercentual(_pctIrrf, _tribGlob['irrf']);
    f['ov_pCSLL'] = sobraPercentual(_pctCsll, _tribGlob['csll']);
    f['ov_pTotTribFed'] = sobraPercentual(pFed.text, _tribGlob['pTotTribFed']);
    f['ov_pTotTribEst'] = sobraPercentual(pEst.text, _tribGlob['pTotTribEst']);
    f['ov_pTotTribMun'] = sobraPercentual(pMun.text, _tribGlob['pTotTribMun']);
    // CST=00: retenções gravadas como valores literais (derivados dos percentuais reais).
    if (f['pis_CST'] == '00') {
      final b = _baseDasRetencoes();
      final virrf = Dec.percentual(b, Dec.ouZero(pIrrf.text));
      final contrib = _contribuicoesRetidas(b);
      f['vRetIRRF_manual'] = virrf.fixo2();
      f['vRetCSLL_manual'] = contrib.fixo2();
    } else {
      f['vRetIRRF_manual'] = '';
      f['vRetCSLL_manual'] = '';
    }
    return f;
  }

  /// Na hora no Windows; no navegador, a substituição pergunta ao servidor.
  FutureOr<List<Object?>?> _extraSubst([Map<String, dynamic>? s]) {
    final sub = s ?? subst;
    final vencimento = _vencimentoForcado();
    if (sub == null) {
      final extra = <Object?>[];
      final hoje = DateUtils.dateOnly(relogio());
      var competencia = dataIso(hoje);
      if (dataCompetencia.text.trim().isNotEmpty) {
        final data = lerDataDoCampo(dataCompetencia.text);
        if (data == null || data.isAfter(hoje)) {
          throw const FormatException(
            'Informe uma competência válida, até a data de hoje.',
          );
        }
        competencia = dataIso(data);
        extra.add(['dps', 'dCompet', competencia]);
      }
      final emissao = _dhEmiForcado(competencia);
      if (emissao != null) extra.add(emissao);
      extra.addAll(vencimento);
      return extra.isEmpty ? null : extra;
    }
    final emissao = _dhEmiForcado(_imutavel('dCompet'));
    final base = agora<List>('emissao.subst_overrides', {
      'chave': sub['chave'],
      'c_motivo': sub['cMotivo'],
      'x_motivo': sub['xMotivo'] ?? '',
      'imutaveis': _imutaveis(sub),
    });
    if (emissao == null && vencimento.isEmpty) return base;
    return emSeguida(
      base,
      (List l) => <Object?>[...l, ?emissao, ...vencimento],
    );
  }

  // ---- pré-visualização --------------------------------------------------------------- //
  Future<void> aoPrevisualizar() async {
    if (!app.temPermissao('emitir.previa')) {
      app.exigirPermissao('emitir.previa', () => aoPrevisualizar());
      return;
    }
    // Um clique por vez: no Modo Cliente a prévia atravessa a rede.
    if (_previsualizando) return;
    _previsualizando = true;
    try {
      await _previsualizar();
    } finally {
      _previsualizando = false;
    }
  }

  Future<void> _previsualizar() async {
    if (!await _pronto()) return;
    if (!_tribTravado) {
      app.toast('Salve os dados antes de pré-visualizar.', erro: true);
      return;
    }
    Map<String, dynamic> pv;
    Map<String, Object?> argumentos;
    final selecao = _selecao;
    try {
      // Pré-visualizar NÃO grava nada: o serviço vai em memória.
      final form = coletar();
      final erros = await _validar(form);
      if (erros.isNotEmpty) {
        app.toast('Corrija: ${erros.join('; ')}', erro: true);
        return;
      }
      if (!Dec.ouZero(form['vServ'] as String).positivo) {
        app.toast('Informe o valor do serviço.', erro: true);
        return;
      }
      // Substituição em andamento: o XML mostrado inclui o grupo <subst>.
      argumentos = {
        'prestador': app.prestador,
        'tomador': tomador,
        'ambiente': app.ambiente,
        'servico': slug,
        'form': form,
        'extra_overrides': (await _extraSubst()) ?? const [],
      };
      // Na thread do núcleo: montar, validar no XSD e assinar leva centenas de ms, e a tela
      // não pode parar esperando (no modo normal, agora/ja rodaria na thread da tela).
      pv = Map<String, dynamic>.from(await chamar<Map>('emissao.preview', argumentos));
    } on FormatException catch (e) {
      app.toast(e.message, erro: true);
      return;
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    // A prévia é do cliente e do serviço de quando o botão foi clicado.
    if (!mounted || selecao != _selecao) return;
    abrirPreviaEmissao(
      app,
      pv: pv,
      argumentos: argumentos,
      ambiente: ambRotulos[pv['tp_amb']] ?? '',
      assinante: _assinaComo,
    );
  }

  Future<bool> _pronto() async {
    // Clicou logo depois de sair do campo Cliente: resolve agora o que esperaria 0,35 s.
    if (_ddTimer != null) {
      _cancelarTimer();
      _restaurarTomador(avisar: false);
    }
    if (_faltaCliente()) return false;
    if (app.prestador.isEmpty) {
      app.toast('Selecione um prestador.', erro: true);
      return false;
    }
    if (_lendo > 0 || _salvandoTrib) {
      app.toast('Aguarde: os dados do cliente e do serviço ainda estão carregando.', erro: true);
      return false;
    }
    if (subst == null && _virarODia()) {
      app.toast('O dia virou: a competência passou para ${dataCompetencia.text}. Confira e clique de novo.', erro: true);
      _atualizar();
      return false;
    }
    try {
      _dhEmiForcado(subst != null ? _imutavel('dCompet') : _competencia);
    } on FormatException catch (e) {
      app.toast(e.message, erro: true);
      return false;
    }
    // Sempre relido do banco: o certificado pode ter sido excluído com esta tela aberta.
    // (O aviso já faz esta tela reler os procuradores: compara com quem assinava ANTES.)
    final selecao = _selecao;
    final assinavaAntes = _assinanteAtual;
    final tinhaServico = servico != null;
    _conferencia = null;
    if (!await app.certificadosMudaram()) return false;
    final conferido = await (_conferencia ?? Future<bool?>.value(false));
    if (!mounted) return false;
    if (selecao != _selecao) {
      app.toast('O cliente ou o serviço mudou. Confira e clique de novo.', erro: true);
      return false;
    }
    if (tinhaServico && conferido == null) {
      app.toast(
        'Não foi possível conferir quem assina a nota. Tente de novo.',
        erro: true,
      );
      return false;
    }
    if (app.cert.isEmpty) {
      app.toast(
        'Nenhum certificado digital cadastrado para o prestador. Importe um em '
        'Configurações > Certificado.',
        erro: true,
      );
      return false;
    }
    // De novo aqui: a pessoa pode ter mexido no campo Cliente durante a espera.
    if ((tomador ?? '').isEmpty || ddTomador.valor == null) {
      app.toast('Selecione um cliente.', erro: true);
      return false;
    }
    if (servico == null || (slug ?? '').isEmpty) {
      app.toast('Selecione um serviço.', erro: true);
      return false;
    }
    if (tinhaServico && _assinanteAtual != assinavaAntes) {
      app.toast(
        'Os certificados do prestador mudaram. Confira quem assina a nota e tente de novo.',
        erro: true,
      );
      return false;
    }
    return true;
  }

  // ---- emissão -------------------------------------------------------------------------- //
  /// Libera a trava de reentrância do botão Emitir e o reabilita.
  void _liberar() {
    _travaUi = false;
    _atualizar();
  }

  Future<void> aoEmitir() async {
    // TRAVA NA ENTRADA: um 2º clique não pode abrir um segundo "Confirmar emissão".
    if (_travaUi) return;
    _travaUi = true;
    _atualizar();

    if (!await _pronto()) return _liberar();
    if (!_tribTravado) {
      app.toast('Salve os dados antes de emitir.', erro: true);
      return _liberar();
    }
    // Retrato da seleção: o que for salvo e emitido é deste cliente e deste serviço.
    final selecao = _selecao;
    final prest = app.prestador;
    final tom = tomador;
    final serv = slug;
    Map<String, dynamic> form;
    try {
      form = coletar();
      final erros = await _validar(form);
      if (erros.isNotEmpty) {
        app.toast('Corrija o cadastro: ${erros.join('; ')}', erro: true);
        return _liberar();
      }
      // O certificado que vai assinar: o próprio ou o do procurador escolhido.
      final certEmissao = await agora<String>('cadastro.cert_da_emissao', {
        'prestador': prest,
        'form': form,
      });
      final temSenha =
          certEmissao.isNotEmpty &&
          await agora<bool>('cadastro.tem_senha_do_certificado', {
            'prestador': prest,
            'cert': certEmissao,
          });
      if (!temSenha) {
        app.toast(
          'Certificado/senha não configurado. Atualize o certificado na aba Configurações.',
          erro: true,
        );
        return _liberar();
      }
      if (!Dec.ouZero(form['vServ'] as String).positivo) {
        app.toast('Informe o valor do serviço.', erro: true);
        return _liberar();
      }
    } catch (e) {
      app.toast('$e', erro: true);
      return _liberar();
    }
    if (!mounted) return;
    if (selecao != _selecao) {
      app.toast('O cliente ou o serviço mudou. Confira e clique de novo.', erro: true);
      return _liberar();
    }
    // Os pagamentos fecharam com outro valor: a conta não bateria com a nota.
    if (_comPagamentos && subst == null && _vinculoVencido) {
      app.toast(
        'O valor da nota mudou depois do vínculo, que fechou em ${reais(_vinculo!.valor)}. Clique em '
        '"Rever pagamento" e confira antes de emitir.',
        erro: true,
      );
      return _liberar();
    }
    // Mantém o salvamento de descrição/valor ao clicar Emitir. Os tributos estão travados
    // aqui e qualquer edição deles já exigiu "Salvar tributos". No Modo Cliente a gravação
    // espera a conexão voltar, se ela cair no meio (sem desistir em 3 s).
    Future<bool> salvarDados() async {
      try {
        await agora<Object?>('cadastro.save_servico', {
          'origem': 'emitir',
          'prestador': prest,
          'tomador': tom,
          'servico': serv,
          'form': form,
        });
        return true;
      } catch (e) {
        app.toast(
          'Não foi possível salvar no cadastro do cliente: $e',
          erro: true,
        );
        return false;
      }
    }

    final amb = ambRotulos[app.ambiente] ?? '';
    final producao = app.ambiente == ambProducao;
    final cor = producao ? Colors.green.shade700 : Colors.red.shade700;

    void confirmar(List<String> avisosDaHora) {
      late final Dialogo d;
      final vBrl = decimalBrl(form['vServ'] as String);
      final assinaComo = _assinaComo;
      d = Dialogo(
        marcador:
            'confirmar_emissao', // um 2º igual é recusado (anti-duplicidade)
        titulo: (_) => textoTitulo('Confirmar emissão'),
        conteudo: (_) => col(
          [
            Ct(
              cor: cor,
              padding: const EdgeInsets.fromLTRB(10, 5, 10, 5),
              raio: BorderRadius.circular(6),
              child: Tx(
                'AMBIENTE: $amb',
                cor: Colors.white,
                peso: FontWeight.bold,
                tam: Letra.apoio,
                largura: TamanhosEmitir.rotuloAMBIENTEAmb.largura,
                altura: TamanhosEmitir.rotuloAMBIENTEAmb.altura,
                idLayout: 'TamanhosEmitir.rotuloAMBIENTEAmb',
              ),
            ),
            for (final aviso in avisosDaHora) CaixaAvisoRelogio(aviso),
            if (subst != null)
              Ct(
                cor: Colors.orange.shade50,
                raio: BorderRadius.circular(6),
                borda: Border.all(color: Colors.orange.shade300, width: 1),
                padding: const EdgeInsets.fromLTRB(10, 6, 10, 6),
                child: Tx(
                  'SUBSTITUIÇÃO da NFS-e nº ${_ou(subst!['nNFSe'], '—')} — '
                  'a nota antiga será cancelada por substituição.',
                  cor: Colors.orange.shade900,
                  peso: FontWeight.w600,
                  tam: Letra.apoio,
                  largura: TamanhosEmitir
                      .rotuloSUBSTITUICAODaNFSENoOuSubstNNFSe
                      .largura,
                  altura: TamanhosEmitir
                      .rotuloSUBSTITUICAODaNFSENoOuSubstNNFSe
                      .altura,
                  idLayout:
                      'TamanhosEmitir.rotuloSUBSTITUICAODaNFSENoOuSubstNNFSe',
                ),
              ),
            Tx(
              'Cliente: $xnome',
              largura: TamanhosEmitir.rotuloClienteXnome.largura,
              altura: TamanhosEmitir.rotuloClienteXnome.altura,
              idLayout: 'TamanhosEmitir.rotuloClienteXnome',
            ),
            Tx(
              'Serviço: ${form['nome']}',
              largura: TamanhosEmitir.rotuloServicoFormNome.largura,
              altura: TamanhosEmitir.rotuloServicoFormNome.altura,
              idLayout: 'TamanhosEmitir.rotuloServicoFormNome',
            ),
            if (assinaComo.isNotEmpty)
              Tx(
                'Assinada pelo procurador: $assinaComo',
                peso: FontWeight.w600,
                largura: TamanhosEmitir.rotuloAssinadaPeloProcurador.largura,
                altura: TamanhosEmitir.rotuloAssinadaPeloProcurador.altura,
                idLayout: 'TamanhosEmitir.rotuloAssinadaPeloProcurador',
              ),
            Tx(
              'Valor do serviço: ${vBrl.isEmpty ? 'R\$ ${form['vServ']}' : vBrl}',
              largura: TamanhosEmitir
                  .rotuloValorDoServicoVBrlIsEmptyRFormVServ
                  .largura,
              altura: TamanhosEmitir
                  .rotuloValorDoServicoVBrlIsEmptyRFormVServ
                  .altura,
              idLayout:
                  'TamanhosEmitir.rotuloValorDoServicoVBrlIsEmptyRFormVServ',
            ),
            if (Dec.ouZero(form['vDescIncond'] as String).positivo)
              Tx(
                'Desconto incondicionado: ${decimalBrl(form['vDescIncond'] as String)}',
                largura: TamanhosEmitir
                    .rotuloDescontoIncondicionadoDecimalBrlFormVDescIncondAsString
                    .largura,
                altura: TamanhosEmitir
                    .rotuloDescontoIncondicionadoDecimalBrlFormVDescIncondAsString
                    .altura,
                idLayout: 'TamanhosEmitir.rotuloDescontoIncondicionadoDecimalBrlFormVDescIncondAsString',
              ),
            if (Dec.ouZero(form['vDescCond'] as String).positivo)
              Tx(
                'Desconto condicionado: ${decimalBrl(form['vDescCond'] as String)}',
                largura: TamanhosEmitir
                    .rotuloDescontoCondicionadoDecimalBrlFormVDescCondAsString
                    .largura,
                altura: TamanhosEmitir
                    .rotuloDescontoCondicionadoDecimalBrlFormVDescCondAsString
                    .altura,
                idLayout: 'TamanhosEmitir.rotuloDescontoCondicionadoDecimalBrlFormVDescCondAsString',
              ),
            if (_dataEmissaoManual && _comPagamentos)
              Tx(
                'Data de emissão: ${dataEmissao.text} (anterior a hoje)',
                peso: FontWeight.w600,
                cor: corAviso,
                idLayout: 'Emitir.confirmar.dataEmissao',
              ),
            if (_vinculo != null && _comPagamentos && subst == null)
              Tx(
                'Pagamentos: ${_vinculo!.resumo} (conta "${_vinculo!.conta}"). Só para o seu controle: não '
                'sai na NFS-e.',
                idLayout: 'Emitir.confirmar.pagamentos',
              ),
            Tx(
              'Esta ação transmite a DPS à SEFIN e não pode ser desfeita.'
              '${producao ? '' : ' É uma emissão de teste.'}',
              largura:
                  TamanhosEmitir.rotuloEstaAcaoTransmiteADPSASEFINE.largura,
              altura: TamanhosEmitir.rotuloEstaAcaoTransmiteADPSASEFINE.altura,
              idLayout: 'TamanhosEmitir.rotuloEstaAcaoTransmiteADPSASEFINE',
            ),
          ],
          justa: true,
          idLayout: 'Grupo.emitir.col.4',
        ),
        acoes: (_) => [
          Botao.texto(
            'Cancelar',
            aoClicar: () => app.fecharEsta(d),
            largura: TamanhosEmitir.botaoCancelar2.largura,
            altura: TamanhosEmitir.botaoCancelar2.altura,
            idLayout: 'TamanhosEmitir.botaoCancelar2',
          ),
          Botao(
            producao ? 'Confirmar e emitir' : 'Confirmar e emitir ($amb)',
            icone: Icons.send,
            aoClicar: () => _emitir(form, d),
            largura: TamanhosEmitir
                .botaoProducaoConfirmarEEmitirConfirmarEEmitirAmb
                .largura,
            altura: TamanhosEmitir
                .botaoProducaoConfirmarEEmitirConfirmarEEmitirAmb
                .altura,
            idLayout: 'TamanhosEmitir.botaoProducaoConfirmarEEmitirConfirmarEEmitirAmb',
          ),
        ],
        // Fechar por Cancelar, Esc ou "X" destrava o botão Emitir do mesmo jeito.
        aoFechar: _liberar,
        idLayout: 'Janela.emitir.Dialogo.3',
      );
      app.mostrarDialogo(d);
    }

    // Emitir NFS-e exige nível 2. O aoCancelar é OBRIGATÓRIO: sem ele, cancelar a
    // autorização deixaria o botão Emitir morto.
    app.exigirPermissao('emitir.transmitir', () {
      app.exigirPermissao('emitir.tributos', () async {
        if (!mounted) return;
        if (selecao != _selecao) {
          app.toast('O cliente ou o serviço mudou. Confira e clique de novo.', erro: true);
          return _liberar();
        }
        if (!await salvarDados()) return _liberar();
        // A nota leva a data e a hora do relógio: com ele errado, a confirmação avisa.
        final avisosDaHora = await app.relogio.antesDeEmitir();
        if (!mounted) return;
        if (selecao != _selecao) {
          app.toast('O cliente ou o serviço mudou. Confira e clique de novo.', erro: true);
          return _liberar();
        }
        confirmar(avisosDaHora);
      }, aoCancelar: _liberar);
    }, aoCancelar: _liberar);
  }

  /// A nota foi emitida: a tela volta ao começo, pronta para a próxima. Só se ela ainda mostra
  /// a nota que foi emitida (a pessoa pode ter trocado de cliente ou de serviço no meio).
  void _limparDepoisDaEmissao(String op, String prest, String tom, String serv) {
    if (!mounted || app.prestador != prest || tomador != tom || slug != serv) {
      registrar('[$op] Tela de emissão mantida: o cliente ou o serviço mudou durante o envio.');
      return;
    }
    _limparTela();
    registrar('[$op] Tela de emissão limpa depois da emissão.');
  }

  /// Devolve a tela Emitir ao estado utilizável.
  void _reabilitar() {
    _emitindo = false;
    _travaUi = false;
    _atualizar();
  }

  static final _aleatorio = math.Random();

  void _emitir(Map<String, dynamic> form, Dialogo d) {
    // Confirmou: o gancho de fechamento NÃO reabilita o botão aqui — quem devolve a tela
    // é _reabilitar, no fim da emissão.
    d.aoFechar = null;
    app.fecharEsta(d); // fecha por IDENTIDADE
    _emitindo = true;
    _travaUi = true;
    _atualizar();

    // RETRATO do contexto: a emissão leva segundos e nada impede o usuário de trocar de
    // cliente, de prestador ou de ambiente nesse meio-tempo.
    final op = [
      for (var i = 0; i < 8; i++) _aleatorio.nextInt(16).toRadixString(16),
    ].join();
    final sorteio = math.Random.secure();
    final protocolo = [
      for (var i = 0; i < 32; i++) sorteio.nextInt(16).toRadixString(16),
    ].join();
    final prest = app.prestador;
    final cert = app.cert;
    final ambCod = app.ambiente;
    final tom = tomador!;
    final serv = slug!;
    final nome = xnome;
    final sub = subst == null ? null : Map<String, dynamic>.of(subst!);
    final amb = ambRotulos[ambCod] ?? '';
    final vinculo = _comPagamentos && sub == null ? _vinculo : null;
    final pagamentos = vinculo?.paraNucleo(
      servicoNome: _ou(servico?['nome'], serv),
      tomadorNome: nome,
      competencia: (_competencia ?? dataIso(relogio())).substring(0, 7),
    );
    registrar(
      '[$op] Emissão iniciada: prestador=$prest tomador=$tom serviço=$serv '
      'ambiente=$ambCod valor=${form['vServ']}'
      '${sub != null ? ' SUBSTITUI chave=${sub['chave']}' : ''}'
      '${_dataEmissaoManual ? ' dataEmissao=${dataEmissao.text}' : ''}'
      '${vinculo != null ? ' pagamentos=${vinculo.pagamentos.length} agendamentos=${vinculo.agendamentos.length} (${reais(vinculo.valor)})' : ''}',
    );
    // Aviso de progresso: fica na tela até a transmissão terminar.
    final ht = app.toastProgresso(
      '${sub != null ? 'Substituindo' : 'Emitindo'} NFS-e ($amb) para $nome…',
    );
    final ctx = (
      op: op,
      prest: prest,
      amb: ambCod,
      tomador: tom,
      slug: serv,
      xnome: nome,
      subst: sub,
    );

    app.emSegundoPlano(() async {
      Map<String, dynamic> resultado;
      Map<String, dynamic> oficial;
      String numero;
      try {
        resultado = Map<String, dynamic>.from(
          await chamar<Map>('emissao.emitir', {
            'prestador': prest,
            'tomador': tom,
            'servico': serv,
            'cert': cert,
            'ambiente': ambCod,
            'protocolo': protocolo,
            'extra_overrides': (await _extraSubst(sub)) ?? const [],
            'pagamentos': ?pagamentos,
          }),
        );
        oficial = Map<String, dynamic>.from(
          (resultado['official_nfse'] as Map?) ?? const {},
        );
        numero = _ou(oficial['nNFSe'], '?');
      } on ErroNucleo catch (e) {
        final dados = e.dados is Map
            ? Map<String, dynamic>.from(e.dados as Map)
            : <String, dynamic>{};
        if (e.tipo == 'TransmissionPending') {
          app.toastFim(
            ht,
            'Não foi possível transmitir agora a NFS-e de $nome ($amb).',
            erro: true,
          );
          registrar(
            '[$op] Transmissão indisponível (prestador=$prest tomador=$tom '
            'nDPS=${dados['n_dps']} chave=${_ou(dados['chave'], '-')}): $e',
            nivel: 'error',
          );
          if (((dados['chave'] as String?) ?? '').isNotEmpty) {
            await _filaPosAceite(e, dados, ctx, form);
          } else {
            _mostrarFalhaTransmissao(e, dados, ctx, form);
          }
        } else if (app.usarAmbienteDoServidor(e, prest)) {
          app.toastFim(ht, '$e', aviso: true);
        } else if (e.tipo == 'SubstituicaoPendente' ||
            e.tipo == 'EmissaoEmFila') {
          app.toastFim(ht, '$e', aviso: true);
          app.refazerAvisoFila?.call();
          app.notasMudaram();
          if (sub != null) _limparSubstSeFor(sub['chave'] as String);
          // Em contingência os pagamentos já ficaram com a DPS: noutra emissão, seriam lançados de novo.
          if (vinculo != null) {
            final r = dados['pagamentos'];
            final gravados = r is Map;
            registrar(
              '[$op] Pagamentos vinculados à DPS nº ${dados['n_dps']} em contingência: '
              '${gravados ? 'registrados na conta ${r['conta']}' : dados['pagamentos_erro'] ?? 'na fila'}.',
            );
            app.toast(
              'Os pagamentos ficaram guardados com a DPS${gravados ? ', na conta "${r['nome']}" de Pagamentos' : ''}, '
              'e passam para a NFS-e quando ela sair.',
            );
            if (identical(_vinculo, vinculo)) {
              _vinculo = null;
              _atualizar();
            }
          }
        } else if (e.tipo == 'EmissionRejected') {
          app.toastFim(
            ht,
            'NFS-e de $nome ($amb) REJEITADA pela SEFIN.',
            erro: true,
          );
          registrar(
            '[$op] Emissão rejeitada (prestador=$prest tomador=$tom '
            'HTTP ${dados['status_code']}): $e',
            nivel: 'error',
          );
          _mostrarErro(
            '$e',
            dados: dados,
            // A SEFIN já tem outra nota com este número: a numeração se acerta na hora.
            numeracao: dados['numero_de_outra_nota'] == true
                ? (prestador: prest, ambiente: ambCod, nDps: '${dados['n_dps'] ?? ''}')
                : null,
          );
        } else {
          app.toastFim(
            ht,
            'Falha na emissão da NFS-e de $nome ($amb).',
            erro: true,
          );
          registrar(
            '[$op] Falha na emissão (prestador=$prest tomador=$tom): $e',
            nivel: 'error',
          );
          _mostrarErro(
            '$e',
            dados: dados,
            numeroEmitida: dados['current_nfse_number']?.toString(),
          );
        }
        _reabilitar();
        return;
      } catch (e, pilha) {
        app.toastFim(
          ht,
          'Falha na emissão da NFS-e de $nome ($amb).',
          erro: true,
        );
        registrar(
          '[$op] Erro inesperado na emissão (prestador=$prest tomador=$tom): $e\n$pilha',
          nivel: 'error',
        );
        _mostrarErro('$e', detalhes: '$pilha');
        _reabilitar();
        return;
      }

      // ------------------------------------------------------------------ //
      // A NOTA FOI EMITIDA. Daqui pra frente NADA pode dizer "falha na emissão": cada
      // passo tem o SEU tratamento e nenhum derruba o veredicto.
      // ------------------------------------------------------------------ //
      _reabilitar(); // libera a tela JÁ, sem esperar e-mail
      final chaveNova = _ou(oficial['chaveAcesso'], '');
      registrar(
        '[$op] NFS-e emitida: nº $numero chave ${chaveNova.isEmpty ? '?' : chaveNova} '
        '(prestador=$prest tomador=$tom serviço=$serv)',
      );
      final cofrePendente = resultado['subst_cofre_pendente'] == true;
      if (sub != null) {
        _limparSubstSeFor(sub['chave'] as String);
      }
      app.toastFim(
        ht,
        'NFS-e nº $numero ($amb) emitida para $nome.'
        '${sub == null
            ? ''
            : cofrePendente
            ? ' Substituição da nº ${sub['nNFSe']} autorizada na SEFIN. Atualização do Cofre pendente.'
            : ' A nº ${sub['nNFSe']} foi substituída.'}',
        aviso: cofrePendente,
      );
      app.notasMudaram(); // nova nota: Consulta e Cofre recarregam ao abrir
      // A data de emissão escolhida à mão vale só para esta nota.
      if (_dataEmissaoManual) {
        _dataEmissaoAutomatica();
        _atualizar();
      }
      _limparDepoisDaEmissao(op, prest, tom, serv);
      if (vinculo != null) {
        final erroPagamentos = resultado['pagamentos_erro'];
        if (erroPagamentos is String && erroPagamentos.isNotEmpty) {
          registrar(
            '[$op] Pagamentos vinculados NÃO registrados: $erroPagamentos',
            nivel: 'error',
          );
          app.toast(
            'NFS-e emitida, mas os pagamentos ainda não foram registrados: $erroPagamentos '
            'O programa tenta de novo sozinho quando você abrir Pagamentos.',
            erro: true,
          );
        } else {
          final r = (resultado['pagamentos'] as Map?) ?? const {};
          final ajuste = (r['ajuste'] as num?)?.toInt() ?? 0;
          final diferenca = vinculo.agendamentos.isNotEmpty
              ? 'a diferença entrou no último agendamento'
              : ajuste > 0
              ? 'a diferença ficou em aberto, com vencimento hoje'
              : 'o recebido ficou como você informou';
          registrar(
            '[$op] Pagamentos vinculados registrados na conta ${r['conta']}: '
            'lançamentos ${r['lancamentos'] ?? 'já gravados'}, ajuste ${reais(ajuste)}.',
          );
          app.toast(
            'Pagamentos registrados na conta "${r['nome'] ?? vinculo.conta}".'
            '${ajuste == 0 ? '' : ' A nota saiu ${reais(ajuste.abs())} ${ajuste > 0 ? 'acima' : 'abaixo'} do estimado: $diferenca.'}',
          );
        }
        if (identical(_vinculo, vinculo)) {
          _vinculo = null;
          _atualizar();
        }
      }
      // Primeira NFS-e em produção: a janela de doação com fogos, uma vez só, depois de fechar o
      // resultado (nunca no meio da emissão).
      final lembrarDoacao = await doacaoAposEmissao(producao: ambCod == '1');
      try {
        _mostrarResultado(
          resultado,
          aoFechar: lembrarDoacao
              ? () => Future.delayed(
                  const Duration(milliseconds: 400),
                  () => abrirDoacao(app, primeira: true),
                )
              : null,
        );
      } catch (e) {
        registrar(
          '[$op] NFS-e nº $numero EMITIDA — falhou só a exibição do resultado: $e',
          nivel: 'error',
        );
      }
      // E-mail automático FORA do caminho crítico da emissão. Pela chamada que espera: no Modo
      // Cliente, uma emissão entregue logo depois de uma queda chega com a conexão ainda se
      // refazendo, e a leitura imediata (ja) falharia sem mandar o e-mail.
      try {
        final cfg = Map<String, dynamic>.from(
          await chamar<Map>('correio.get_settings', {'prestador': prest}),
        );
        if (!emailAutoPara(cfg, ambCod)) return;
      } catch (e) {
        registrar(
          '[$op] Não foi possível ler a configuração de e-mail: $e',
          nivel: 'error',
        );
        return;
      }
      enviarNfseEmail(
        app,
        prest: prest,
        aposEmissao: true,
        tomador: tom,
        chave: chaveNova,
        ambiente: ambCod,
        rotulo: 'NFS-e nº $numero ($amb)',
      );
    });
  }

  Map<String, Object?>? _substDaFila(Map<String, dynamic>? sub) => sub == null
      ? null
      : {
          'chave': sub['chave'],
          'nNFSe': sub['nNFSe'],
          'cMotivo': sub['cMotivo'],
          'xMotivo': sub['xMotivo'],
          'tomador': sub['tomador'],
        };

  Future<void> _enfileirar(
    Map<String, dynamic> dados,
    _Contexto ctx,
    Map<String, dynamic> form,
  ) async {
    // No Modo Cliente, espera a conexão voltar se ela cair no meio.
    await agora<Object?>('emissao.enqueue_pendente', {
      'prestador': ctx.prest,
      'tomador': ctx.tomador,
      'servico': ctx.slug,
      'tomador_nome': ctx.xnome,
      'valor': form['vServ'],
      'exc': dados,
      'subst': _substDaFila(ctx.subst),
    });
  }

  /// Nota ACEITA pela SEFIN mas sem o XML baixado: não há escolha a fazer (o número já foi
  /// consumido) — entra direto na fila, que conclui o download sozinha.
  Future<void> _filaPosAceite(
    ErroNucleo ex,
    Map<String, dynamic> dados,
    _Contexto ctx,
    Map<String, dynamic> form,
  ) async {
    final sub = ctx.subst;
    final chave = dados['chave'] as String;
    try {
      await _enfileirar(dados, ctx, form);
    } catch (e2) {
      _mostrarErro(
        'A NFS-e FOI ACEITA pela SEFIN (chave $chave), mas o XML não baixou e a '
        'fila falhou: $e2. Use o Recarregar da Consulta mais tarde.',
        dados: dados,
        numeroEmitida: '${dados['n_dps']}',
      );
      return;
    }
    if (sub != null) {
      _limparSubstSeFor(sub['chave'] as String);
    }
    registrar(
      '[${ctx.op}] NFS-e aceita sem XML baixado -> fila (nDPS=${dados['n_dps']} '
      'chave=$chave prestador=${ctx.prest})',
    );
    app.toast(
      'NFS-e ACEITA pela SEFIN, mas o XML ainda não baixou — ficou na fila '
      'para concluir o download automaticamente.',
      erro: true,
    );
    // A nota existe na SEFIN: a tela limpa, como depois de uma emissão concluída.
    _limparDepoisDaEmissao(ctx.op, ctx.prest, ctx.tomador, ctx.slug);
    app.refazerAvisoFila?.call();
    if (app.prestador == ctx.prest && app.navAtual == 2)
      app.recarregarConsulta?.call();
  }

  /// Falha de TRANSMISSÃO (não de negócio): oferece descartar o envio ou guardar a DPS na
  /// fila de contingência. DECISÃO OBRIGATÓRIA: Esc não fecha.
  void _mostrarFalhaTransmissao(
    ErroNucleo ex,
    Map<String, dynamic> dados,
    _Contexto ctx,
    Map<String, dynamic> form,
  ) {
    final sub = ctx.subst;
    final nDps = dados['n_dps'];
    final serie = dados['serie'];
    late final Dialogo d;
    // Uma decisão só: enquanto a fila grava (no Modo Cliente, pela rede), os botões esperam.
    var decidindo = false;

    Future<void> descartar() async {
      if (decidindo) return;
      decidindo = true;
      app.fecharEsta(d);
      // Guarda a DPS assinada fora da fila: é o único insumo para resgate se a SEFIN tiver
      // processado o envio sem responder.
      try {
        await agora<Object?>('emissao.arquivar_dps_descartada', {
          'prestador': ctx.prest,
          'exc': dados,
          'tomador': ctx.tomador,
          'tomador_nome': ctx.xnome,
        });
      } catch (e) {
        registrar(
          '[${ctx.op}] Falha ao arquivar a DPS descartada: $e',
          nivel: 'error',
        );
      }
      registrar(
        '[${ctx.op}] Envio descartado pelo usuário (nDPS=$nDps série=$serie '
        'prestador=${ctx.prest})',
      );
      app.toast(
        'Envio descartado. Se a SEFIN tiver processado esta DPS, o número '
        '$nDps já está consumido lá.',
        erro: true,
      );
    }

    Future<void> fila() async {
      if (decidindo) return;
      decidindo = true;
      d.atualizar();
      try {
        await _enfileirar(dados, ctx, form);
      } catch (e2) {
        decidindo = false;
        d.atualizar();
        app.toast('Não foi possível adicionar à fila: $e2', erro: true);
        return;
      }
      registrar(
        '[${ctx.op}] DPS nº $nDps (série $serie) adicionada à FILA '
        '(prestador=${ctx.prest} tomador=${ctx.tomador})',
      );
      app.fecharEsta(d);
      // A substituição agora vive no registro do pendente: quando o reenvio for aceito, a
      // nota antiga é marcada automaticamente.
      if (sub != null) _limparSubstSeFor(sub['chave'] as String);
      app.toast(
        'DPS nº $nDps adicionada à fila — reenvio automático a cada 5 min.',
      );
      app.refazerAvisoFila?.call();
      if (app.prestador == ctx.prest && app.navAtual == 2)
        app.recarregarConsulta?.call();
    }

    d = Dialogo(
      marcador: '_modal_obrigatorio_',
      titulo: (_) => LinhaTitulo([
        Icon(Icons.wifi_off, color: Colors.orange.shade800),
        textoTitulo('Não foi possível transmitir'),
      ], espaco: 10),
      largura: 560,
      conteudo: (_) => col(
        [
          Tx(
            'Motivo: $ex',
            selecionavel: true,
            largura: TamanhosEmitir.rotuloMotivoEx.largura,
            altura: TamanhosEmitir.rotuloMotivoEx.altura,
            idLayout: 'TamanhosEmitir.rotuloMotivoEx',
          ),
          Tx(
            'A DPS nº $nDps (série $serie) já está pronta e assinada. '
            'O que deseja fazer?',
            largura: TamanhosEmitir.rotuloADPSNoNDpsSerieSerieJaEsta.largura,
            altura: TamanhosEmitir.rotuloADPSNoNDpsSerieSerieJaEsta.altura,
            idLayout: 'TamanhosEmitir.rotuloADPSNoNDpsSerieSerieJaEsta',
          ),
          Tx(
            '• Adicionar à fila: o número fica RESERVADO, a nota aparece na '
            'Consulta como PENDENTE (linha laranja) e o envio é retentado '
            'automaticamente a cada 5 minutos — ou na hora, pelo botão Reenviar.',
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            largura: TamanhosEmitir
                .rotuloAdicionarAFilaONumeroFicaRESERVADOA
                .largura,
            altura:
                TamanhosEmitir.rotuloAdicionarAFilaONumeroFicaRESERVADOA.altura,
            idLayout:
                'TamanhosEmitir.rotuloAdicionarAFilaONumeroFicaRESERVADOA',
          ),
          Tx(
            '• Descartar: nada é gravado aqui. Como a SEFIN não respondeu, NÃO '
            'há como saber se ela chegou a processar esta DPS; se tiver '
            'processado, a próxima emissão com o nº $nDps será rejeitada '
            '(E0014).',
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            largura: TamanhosEmitir
                .rotuloDescartarNadaEGravadoAquiComoASEFIN
                .largura,
            altura:
                TamanhosEmitir.rotuloDescartarNadaEGravadoAquiComoASEFIN.altura,
            idLayout:
                'TamanhosEmitir.rotuloDescartarNadaEGravadoAquiComoASEFIN',
          ),
        ],
        justa: true,
        idLayout: 'Grupo.emitir.col.5',
      ),
      acoes: (_) => [
        Botao.contorno(
          'Descartar envio',
          desabilitado: decidindo,
          aoClicar: descartar,
          largura: TamanhosEmitir.botaoDescartarEnvio.largura,
          altura: TamanhosEmitir.botaoDescartarEnvio.altura,
          idLayout: 'TamanhosEmitir.botaoDescartarEnvio',
        ),
        Botao(
          'Adicionar à fila',
          icone: Icons.schedule_send,
          desabilitado: decidindo,
          aoClicar: fila,
          largura: TamanhosEmitir.botaoAdicionarAFila.largura,
          altura: TamanhosEmitir.botaoAdicionarAFila.altura,
          idLayout: 'TamanhosEmitir.botaoAdicionarAFila',
        ),
      ],
      idLayout: 'Janela.emitir.Dialogo.4',
    );
    app.mostrarDialogo(d);
  }

  Widget _avisoLaranja(Widget conteudo) => Ct(
    cor: Colors.orange.shade50,
    raio: BorderRadius.circular(6),
    borda: Border.all(color: Colors.orange.shade300, width: 1),
    padding: const EdgeInsets.fromLTRB(10, 8, 10, 8),
    child: conteudo,
  );

  void _mostrarResultado(
    Map<String, dynamic> resultado, {
    VoidCallback? aoFechar,
  }) {
    final oficial = Map<String, dynamic>.from(
      (resultado['official_nfse'] as Map?) ?? const {},
    );
    final danfse = Map<String, dynamic>.from(
      (resultado['danfse'] as Map?) ?? const {},
    );
    final numero = _ou(oficial['nNFSe'], '?');
    final chave = _ou(oficial['chaveAcesso'], '?');
    final email = resultado['email'] is Map
        ? Map<String, dynamic>.from(resultado['email'] as Map)
        : null;
    final ambiente = switch ('${oficial['tipoAmbiente'] ?? ''}') {
      '1' => 'Produção',
      '2' => 'Homologação',
      _ => '',
    };
    // À esquerda, a DANFSe e o XML da nota (do banco de notas, como na Consulta); à direita, o
    // OK. Reenviar o e-mail fica na Consulta. Esc, ENTER e o "X" do título também fecham.
    app.mostrarDialogo(
      Dialogo(
        marcador: '_enter_fecha_',
        aoFechar: aoFechar,
        acaoEsquerda: chave == '?'
            ? null
            : (_) => lin(
                [
                  Botao.texto(
                    'Visualizar DANFSe',
                    icone: Icons.picture_as_pdf_outlined,
                    aoClicar: () => abrirDanfse(app, chave, rotulo: 'NFS-e nº $numero'),
                    idLayout: 'Emitir.resultado.danfse',
                  ),
                  Botao.texto(
                    'Baixar XML',
                    icone: Icons.download_for_offline_outlined,
                    aoClicar: () => unawaited(
                      baixarXmlDaNota(app, chave: chave, numero: numero, ambiente: ambiente),
                    ),
                    idLayout: 'Emitir.resultado.xml',
                  ),
                ],
                idLayout: 'Grupo.emitir.resultado.arquivos',
              ),
        titulo: (_) => app.tituloComX('Emissão concluída'),
        largura: 520,
        conteudo: (_) => col(
          [
            lin([
              Icon(Icons.check_circle, color: Colors.green.shade600),
              Tx(
                'NFS-e nº $numero emitida!',
                tam: Letra.subtitulo,
                peso: FontWeight.bold,
                largura: TamanhosEmitir.rotuloNFSENoNumeroEmitida.largura,
                altura: TamanhosEmitir.rotuloNFSENoNumeroEmitida.altura,
                idLayout: 'TamanhosEmitir.rotuloNFSENoNumeroEmitida',
              ),
            ], idLayout: 'Grupo.emitir.lin.1'),
            col(
              [
                const Tx('Chave de acesso:', idLayout: 'Texto.emitir.resultado.chave'),
                lin(
                  [
                    Flexible(
                      child: Tx(
                        chave,
                        selecionavel: true,
                        largura: TamanhosEmitir.rotuloChaveDeAcessoNChave.largura,
                        altura: TamanhosEmitir.rotuloChaveDeAcessoNChave.altura,
                        idLayout: 'TamanhosEmitir.rotuloChaveDeAcessoNChave',
                      ),
                    ),
                    if (chave != '?')
                      BotaoCopiar(
                        app: app,
                        texto: chave,
                        oQue: 'Copiar chave de acesso',
                        copiado: 'Chave de acesso copiada',
                        tamanho: 14,
                        estilo: estiloCopiarNoTexto,
                        largura: TamanhosEmitir.botaoCopiarChaveAoLado.largura,
                        altura: TamanhosEmitir.botaoCopiarChaveAoLado.altura,
                        idLayout: 'TamanhosEmitir.botaoCopiarChaveAoLado',
                      ),
                  ],
                  espaco: 4,
                  idLayout: 'Grupo.emitir.resultado.chave',
                ),
              ],
              justa: true,
              espaco: 0,
              idLayout: 'Grupo.emitir.resultado.colunaChave',
            ),
            if (resultado['recuperada_e0014'] == true)
              // A nota NÃO foi gerada agora: a SEFIN respondeu que a DPS já tinha sido
              // processada e a chave veio da consulta. Nunca silencioso.
              _avisoLaranja(
                Tx(
                  'Esta NFS-e JÁ EXISTIA na SEFIN com o nº $numero (envio anterior). Os '
                  'dados acima vieram do XML oficial, não do que você acabou de montar — '
                  'CONFIRA o valor e o serviço.',
                  cor: Colors.orange.shade900,
                  peso: FontWeight.w600,
                  tam: Letra.apoio,
                  largura:
                      TamanhosEmitir.rotuloEstaNFSEJAEXISTIANaSEFINCom.largura,
                  altura:
                      TamanhosEmitir.rotuloEstaNFSEJAEXISTIANaSEFINCom.altura,
                  idLayout: 'TamanhosEmitir.rotuloEstaNFSEJAEXISTIANaSEFINCom',
                ),
              ),
            if (danfse.isNotEmpty && danfse['generated'] != true)
              _avisoLaranja(
                col(
                  [
                    Tx(
                      danfseIndisponivel,
                      tam: Letra.apoio,
                      cor: Colors.orange.shade900,
                      largura: TamanhosEmitir.rotuloDanfseIndisponivel.largura,
                      altura: TamanhosEmitir.rotuloDanfseIndisponivel.altura,
                      idLayout: 'TamanhosEmitir.rotuloDanfseIndisponivel',
                    ),
                    lin(
                      [
                        Botao.texto(
                          'Abrir Consulta Pública',
                          icone: Icons.open_in_new,
                          aoClicar: () => abrirUrl(
                            app,
                            ja<String>('consulta.url_nfse', {
                              'ambiente': '${oficial['tipoAmbiente'] ?? ''}',
                            }),
                          ),
                          largura:
                              TamanhosEmitir.botaoAbrirConsultaPublica.largura,
                          altura:
                              TamanhosEmitir.botaoAbrirConsultaPublica.altura,
                          idLayout: 'TamanhosEmitir.botaoAbrirConsultaPublica',
                        ),
                        Botao.texto(
                          'Copiar chave',
                          icone: Icons.content_copy,
                          aoClicar: () => copiar(app, chave),
                          largura: TamanhosEmitir.botaoCopiarChave.largura,
                          altura: TamanhosEmitir.botaoCopiarChave.altura,
                          idLayout: 'TamanhosEmitir.botaoCopiarChave',
                        ),
                      ],
                      espaco: 4,
                      justa: true,
                      idLayout: 'Grupo.emitir.lin.2',
                    ),
                  ],
                  justa: true,
                  espaco: 6,
                  idLayout: 'Grupo.emitir.col.7',
                ),
              ),
            if (email != null)
              email['sent'] == true
                  ? Tx(
                      'E-mail enviado para ${email['to']}.',
                      cor: Colors.green.shade700,
                      tam: Letra.apoio,
                      largura:
                          TamanhosEmitir.rotuloEMailEnviadoParaEmailTo.largura,
                      altura:
                          TamanhosEmitir.rotuloEMailEnviadoParaEmailTo.altura,
                      idLayout: 'TamanhosEmitir.rotuloEMailEnviadoParaEmailTo',
                    )
                  : Tx(
                      'E-mail automático não foi enviado: '
                      '${email['error'] ?? 'erro desconhecido'}',
                      cor: Colors.orange.shade800,
                      tam: Letra.apoio,
                      largura: TamanhosEmitir
                          .rotuloEMailAutomaticoNaoFoiEnviadoEmailError
                          .largura,
                      altura: TamanhosEmitir
                          .rotuloEMailAutomaticoNaoFoiEnviadoEmailError
                          .altura,
                      idLayout: 'TamanhosEmitir.rotuloEMailAutomaticoNaoFoiEnviadoEmailError',
                    ),
          ],
          justa: true,
          idLayout: 'Grupo.emitir.col.6',
        ),
        acoes: (_) => [
          Botao(
            'OK',
            aoClicar: app.fecharDialogo,
            largura: TamanhosEmitir.botaoOK.largura,
            altura: TamanhosEmitir.botaoOK.altura,
            idLayout: 'TamanhosEmitir.botaoOK',
          ),
        ],
        idLayout: 'Janela.emitir.Dialogo.5',
      ),
    );
  }

  /// A SEFIN tem outra nota com o número da DPS recusada: sincroniza o Cofre (só com a permissão;
  /// o núcleo respeita o limite de consultas do ADN e não sincroniza duas vezes ao mesmo tempo)
  /// para saber até onde os números já foram usados, e passa o próximo número para depois deles.
  /// Sem sincronizar, pula ao menos o número recusado: se o seguinte também já foi usado, a
  /// próxima recusa pula mais um. Devolve o texto para a janela da falha e se o próximo número
  /// foi acertado.
  Future<({String texto, bool acertou})> _acertarNumeracao(
    ({String prestador, String ambiente, String nDps}) n,
  ) async {
    var cofre = 'sem permissão';
    if (app.temPermissao('cofre.sincronizar')) {
      registrar('[emitir] DPS ${n.nDps} já usada na SEFIN: sincronizando o Cofre (ambiente ${n.ambiente}).');
      try {
        final r = await chamar<Map>('cofre.sincronizar', {'dono': n.prestador, 'amb': n.ambiente});
        cofre = 'sincronizado (${r['novas'] ?? 0} nota(s) nova(s))';
      } on ErroNucleo catch (e) {
        // Consulta recente (limite do ADN), outra sincronização em andamento, sem rede…
        cofre = e.tipo == 'CofreRecente' ? 'consultado há pouco' : 'não sincronizado';
        registrar('[emitir] Cofre não sincronizado para acertar a numeração: $e', nivel: 'warning');
      } catch (e) {
        cofre = 'não sincronizado';
        registrar('[emitir] Cofre não sincronizado para acertar a numeração: $e', nivel: 'warning');
      }
    }
    try {
      final r = await chamar<Map>('emissao.pular_numeros_usados', {
        'prestador': n.prestador,
        'ambiente': n.ambiente,
        'n_dps': n.nDps,
      });
      final proximo = r['proximo'];
      registrar(
        '[emitir] Numeração acertada depois da DPS ${n.nDps}: Cofre $cofre, '
        'com nota até ${r['com_nota_ate']}, próximo ${r['proximo_antes']} -> $proximo.',
      );
      final sincronizou = cofre.startsWith('sincronizado') || cofre == 'consultado há pouco';
      // "DPS", não "nota": o número da NFS-e é outro (a SEFIN numera a nota).
      return (
        texto: sincronizou
            ? 'Numeração acertada pelo Cofre: a próxima DPS sai com o nº $proximo.'
            : 'A próxima DPS sai com o nº $proximo. Sem ${cofre == 'sem permissão' ? 'permissão para sincronizar' : 'sincronizar'} '
                  'o Cofre, ele pode já ter sido usado: se a SEFIN recusar de novo, o número '
                  'seguinte é tentado.',
        acertou: true,
      );
    } catch (e) {
      registrar('[emitir] Falha ao acertar a numeração depois da DPS ${n.nDps}: $e', nivel: 'error');
      return (texto: 'Não foi possível acertar a numeração: $e', acertou: false);
    }
  }

  void _mostrarErro(
    String mensagem, {
    Map<String, dynamic> dados = const {},
    String? detalhes,
    String? numeroEmitida,
    ({String prestador, String ambiente, String nDps})? numeracao,
  }) {
    // Número de DPS já usado: o andamento do acerto aparece na janela.
    var acerto = numeracao == null ? null : 'Acertando a numeração…';
    var acertando = numeracao != null;
    // Acertada a numeração, sai da mensagem a orientação de acertar à mão (o núcleo manda a frase
    // à parte em "orientacao").
    var texto = mensagem;
    final caminhoLog = dados['log_path'] as String?;
    final registro = dados['log_emissao'];
    final temLog = registro is Map || (caminhoLog ?? '').isNotEmpty;
    final destino = switch (dados['bloqueio']) {
      'fila' => 2,
      'lote' || 'reserva' => 5,
      _ => null,
    };
    final emitida = (numeroEmitida ?? '').isNotEmpty;
    // Número preenchido = a SEFIN ACEITOU a nota; só o pós-aceite falhou. O título tem de
    // gritar que NÃO é para reemitir.
    final titulo = lin(
      emitida
          ? [
              Icon(Icons.warning_amber, color: Colors.orange.shade800),
              textoTitulo('NFS-e nº $numeroEmitida EMITIDA — não reemita'),
            ]
          : [
              Icon(Icons.error, color: Colors.red.shade600),
              textoTitulo('Falha na emissão'),
            ],
      espaco: 8,
      justa: true,
      idLayout: 'Grupo.emitir.lin.3',
    );
    late final Dialogo d;
    d = Dialogo(
        titulo: (_) => app.tituloComX(titulo),
        largura: 560,
        conteudo: (_) => col(
          [
            if (emitida)
              _avisoLaranja(
                Tx(
                  'A nota nº $numeroEmitida EXISTE na SEFIN e o número já foi '
                  'consumido. Emitir de novo geraria uma NOTA DUPLICADA. '
                  'Confira na Consulta ou no portal nacional.',
                  cor: Colors.orange.shade900,
                  peso: FontWeight.w600,
                  tam: Letra.apoio,
                  largura: TamanhosEmitir
                      .rotuloANotaNoNumeroEmitidaEXISTENaSEFINE
                      .largura,
                  altura: TamanhosEmitir
                      .rotuloANotaNoNumeroEmitidaEXISTENaSEFINE
                      .altura,
                  idLayout:
                      'TamanhosEmitir.rotuloANotaNoNumeroEmitidaEXISTENaSEFINE',
                ),
              ),
            Tx(
              texto,
              selecionavel: true,
              largura: TamanhosEmitir.rotuloMensagem.largura,
              altura: TamanhosEmitir.rotuloMensagem.altura,
              idLayout: 'TamanhosEmitir.rotuloMensagem',
            ),
            if (acerto != null)
              lin(
                [
                  acertando
                      ? anel(tamanho: 16, traco: 2)
                      : Ico(Icons.tune, tamanho: 18, idLayout: 'Emitir.falha.numeracao.icone'),
                  Expanded(
                    child: Tx(
                      acerto!,
                      peso: FontWeight.w600,
                      idLayout: 'Emitir.falha.numeracao',
                    ),
                  ),
                ],
                cruzado: CrossAxisAlignment.start,
                idLayout: 'Grupo.emitir.falha.numeracao',
              ),
            if ((detalhes ?? '').isNotEmpty)
              ExpansionTile(
                maintainState: false,
                initiallyExpanded: false,
                enableFeedback: true,
                showTrailingIcon: true,
                title: Tx(
                  'Detalhes técnicos',
                  largura: TamanhosEmitir.rotuloDetalhesTecnicos.largura,
                  altura: TamanhosEmitir.rotuloDetalhesTecnicos.altura,
                  idLayout: 'TamanhosEmitir.rotuloDetalhesTecnicos',
                ),
                children: [
                  Ct(
                    padding: const EdgeInsets.all(10),
                    child: Tx(
                      detalhes!,
                      selecionavel: true,
                      tam: Letra.apoio,
                      largura: TamanhosEmitir.rotuloDetalhes.largura,
                      altura: TamanhosEmitir.rotuloDetalhes.altura,
                      idLayout: 'TamanhosEmitir.rotuloDetalhes',
                    ),
                  ),
                ],
              ),
          ],
          justa: true,
          idLayout: 'Grupo.emitir.col.8',
        ),
        acoes: (_) => [
          if (destino != null &&
              app.temPermissao(App.modulosNavegacao[destino]))
            Botao.texto(
              destino == 2 ? 'Abrir Consultar' : 'Abrir Emitir em Lote',
              icone: destino == 2 ? Icons.search : Icons.library_books_outlined,
              aoClicar: () {
                app.fecharDialogo();
                app.irPara(destino);
              },
              idLayout: 'Emitir.botaoAbrirOrigemBloqueio',
            ),
          // Configurações › Ambiente, onde fica a numeração (só para quem abre Configurações).
          if (numeracao != null &&
              app.abrirAmbiente != null &&
              app.temPermissao(App.modulosNavegacao[3]))
            Botao.texto(
              'Abrir Configurações › Ambiente',
              icone: Icons.tune,
              aoClicar: () {
                registrar('[emitir] Falha da DPS ${numeracao.nDps}: abrindo Configurações › Ambiente.');
                app.fecharEsta(d);
                app.abrirAmbiente?.call();
              },
              idLayout: 'Emitir.falha.abrirAmbiente',
            ),
          if (temLog)
            Botao.texto(
              'Abrir log',
              icone: Icons.article,
              aoClicar: () => mostrarLogEmissao(
                app,
                mensagem: mensagem,
                registro: registro,
                caminho: caminhoLog,
                statusHttp: dados['status_code'],
              ),
              largura: TamanhosEmitir.botaoAbrirLog.largura,
              altura: TamanhosEmitir.botaoAbrirLog.altura,
              idLayout: 'TamanhosEmitir.botaoAbrirLog',
            ),
        ],
        idLayout: 'Janela.emitir.Dialogo.6',
      );
    app.mostrarDialogo(d);
    if (numeracao == null) return;
    unawaited(
      _acertarNumeracao(numeracao).then((r) {
        acerto = r.texto;
        acertando = false;
        final orientacao = '${dados['orientacao'] ?? ''}';
        if (r.acertou && orientacao.isNotEmpty) {
          texto = mensagem.replaceFirst(orientacao, '').trim();
        }
        if (d.aberto) d.atualizar();
      }),
    );
  }

  // ---- desenho ---------------------------------------------------------------------------- //
  static const _rotuloC = TextStyle(fontSize: Letra.texto);

  /// Campo "compacto" da expansão: letra menor nos rótulos/valores + denso.
  Widget _campoC(
    TextEditingController c,
    String rotulo,
    Tamanho tamanho, {
    bool travado = false,
    bool leitura = false,
    bool pct = false,
    bool maiusculas = false,
    bool recalcula = false,
    String? rotuloNaBorda,
    ValueChanged<String>? aoMudar,
  }) => CampoTexto(
    controle: c,
    rotulo: rotulo,
    rotuloNaBorda: rotuloNaBorda,
    largura: tamanho.largura!,
    altura: tamanho.altura,
    tamanhoTexto: Letra.campo,
    estiloRotulo: _rotuloC,
    denso: true,
    desabilitado: travado,
    somenteLeitura: leitura,
    textoSufixo: pct ? const Tx('%', idLayout: 'Texto.emitir.texto2760') : null,
    mascara: pct ? pctVirgula : (maiusculas ? (s) => s.toUpperCase() : null),
    aoMudar: recalcula ? (_) => _recalcular() : aoMudar,
    idLayout: tamanho.id,
  );

  Widget _listaC(
    Suspensa s,
    String rotulo,
    Tamanho tamanho, {
    bool travado = false,
    double? larguraMenu,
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
    tamanhoTexto: Letra.campo,
    estiloRotulo: _rotuloC,
    denso: true,
    larguraMenu: larguraMenu,
    aoSelecionar: aoSelecionar,
    idLayout: tamanho.id,
  );

  Widget _secao(String t) => Tx(
    t,
    tam: Letra.texto,
    peso: FontWeight.bold,
    largura: TamanhosEmitir.rotuloT.largura,
    altura: TamanhosEmitir.rotuloT.altura,
    idLayout: 'TamanhosEmitir.rotuloT:$t',
  );

  Widget _maisCampos() {
    final t = _tribTravado;
    final fase2027 = _fase2027;
    final semCalc = fase2027 || (ddCst.valor ?? '01') == '00';
    final naoRetido = (ddRet.valor ?? '0') == '0';
    // SUBSTITUIÇÃO: a SEFIN não deixa mudar o código de tributação nem o local da prestação
    // — mesmo com a expansão liberada, esses campos ficam travados.
    final imutavel = subst != null && _imutaveis().isNotEmpty;
    Widget catalogo(Catalogo c, String rotulo) => _listaC(
      c.dd,
      rotulo,
      TamanhosTributosEmissao.campoRotulo,
      travado: t || (imutavel && c == cTribNac),
      larguraMenu: larguraMenuCatalogo,
      aoSelecionar: (v) {
        c.por(v ?? '');
        c.dd.avisar();
        if (identical(c, cTribNac)) {
          _acertarIssqnDoCodigo();
          if (_imovel || _condominio) {
            // O município do imóvel e o local da operação são o mesmo: o que já estiver
            // preenchido completa o outro (como no cadastro do serviço).
            if (extras.fLocMun.text.trim().isNotEmpty) {
              cLoc.text = extras.fLocMun.text.trim();
            } else {
              extras.fLocMun.text = cLoc.text.trim();
            }
          }
          if (_imovel && extras.fLocCoprop.text.trim().isEmpty) {
            extras.fLocCoprop.text = '100,00'; // um único locador, o caso comum
          }
        }
        _atualizarCompatibilidade();
        if (identical(c, cTribNac) && cNbs.fora) {
          // Virou aluguel com o NBS de outro serviço, que a SEFIN recusa: escolhe-se de novo.
          cNbs.por('');
          cNbs.dd.avisar();
          _atualizarCompatibilidade();
        }
        _filtrarTributos();
        setState(() {}); // ISSQN, blocos da locação e listas do IBS/CBS
      },
    );
    return ExpansionTile(
      key: _chaveExpansao,
      controller: _expansao,
      maintainState: true,
      initiallyExpanded: _tribAberto,
      // A cor passa do conteúdo (Sangria, em volta); título e campos ficam alinhados com a tela.
      tilePadding: const EdgeInsets.symmetric(horizontal: Medida.sangriaDoPainel),
      childrenPadding: const EdgeInsets.symmetric(horizontal: Medida.sangriaDoPainel),
      backgroundColor: const Color(0x0A6750A4),
      collapsedBackgroundColor: const Color(0x0A6750A4),
      shape: const Border(),
      collapsedShape: const Border(),
      enableFeedback: true,
      showTrailingIcon: true,
      enabled: !travado(context),
      title: Tx(
        'Mais campos do serviço / tributação',
        tam: Letra.texto,
        largura:
            TamanhosTributosEmissao.rotuloMaisCamposDoServicoTributacao.largura,
        altura:
            TamanhosTributosEmissao.rotuloMaisCamposDoServicoTributacao.altura,
        idLayout: 'TamanhosTributosEmissao.rotuloMaisCamposDoServicoTributacao',
      ),
      onExpansionChanged: (aberto) {
        _tribAberto = aberto;
        if (!aberto && !_tribTravado) {
          unawaited(_descartarTributos());
        } else {
          _recalcular();
        }
      },
      children: [
        Ct(
          padding: const EdgeInsets.fromLTRB(0, 4, 0, 12),
          child: col(
            [
              _secao('Serviço'),
              // Na ordem do cadastro do serviço. Em tela larga, tudo numa linha; sem espaço, cada
              // código desce com o campo que o acompanha.
              lin(
                [
                  lin(
                    [
                      CampoMunicipio(
                        codigo: cLoc,
                        rotulo: _imovel || _condominio
                            ? 'Local do imóvel (cMun)'
                            : 'Local de prestação (cMun)',
                        tamanho: TamanhosTributosEmissao.campoLocalDePrestacaoCMun,
                        desabilitado: t || imutavel,
                        compacto: true,
                        aoMudar: (_) {
                          if (_imovel || _condominio) extras.fLocMun.text = cLoc.text.trim();
                        },
                      ),
                      catalogo(cTribNac, 'Código de Tributação Nacional'),
                    ],
                    quebra: true,
                    justa: true,
                    idLayout: 'Grupo.emitir.lin.4.nacional',
                  ),
                  lin(
                    [
                      _campoC(
                        cTribMun,
                        'Cód. Trib. Mun. (cTribMun)',
                        TamanhosTributosEmissao.campoCTribMun,
                        travado: t || imutavel,
                      ),
                      catalogo(cNbs, 'Item da NBS'),
                    ],
                    quebra: true,
                    justa: true,
                    idLayout: 'Grupo.emitir.lin.4.municipal',
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.4',
              ),
              divisor(),
              ...extras.intermediario(travado: t),
              divisor(),
              _secao('Situação tributária'),
              lin(
                [
                  _listaC(
                    ddCst,
                    'Situação tributária do PIS/COFINS (CST)',
                    TamanhosTributosEmissao
                        .campoSituacaoTributariaDoPISCOFINSCST,
                    travado: t || fase2027,
                    aoSelecionar: (_) => _recalcular(),
                  ),
                  _listaC(
                    ddRet,
                    'Tipo de retenção do PIS/COFINS/CSLL',
                    TamanhosTributosEmissao.campoTipoDeRetencaoDoPISCOFINSCSLL,
                    travado: t,
                    aoSelecionar: (_) => _recalcular(),
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.5',
              ),
              lin(
                [
                  _listaC(
                    ddIss,
                    'Tributação do ISSQN',
                    TamanhosTributosEmissao.campoTributacaoDoISSQN,
                    travado: t || _semIssqn,
                  ),
                  _listaC(
                    ddRetIss,
                    'Retenção do ISSQN',
                    TamanhosTributosEmissao.campoRetencaoDoISSQN,
                    travado: t || _semIssqn,
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.6',
              ),
              if (_semIssqn)
                Tx(
                  'Operações 99 (locação, cessão de bens e condomínio) não têm ISSQN: a nota sai com '
                  '"4 - Não Incidência", sem retenção.',
                  tam: Letra.apoio,
                  cor: Colors.grey.shade600,
                  largura: TamanhosTributosEmissao.rotuloOperacao99SemIssqn.largura,
                  altura: TamanhosTributosEmissao.rotuloOperacao99SemIssqn.altura,
                  idLayout: TamanhosTributosEmissao.rotuloOperacao99SemIssqn.id,
                ),
              divisor(),
              _secao('IBS/CBS'),
              Marcar(
                valor: rtcPlataformaDigital,
                rotulo: rotuloPlataformaDigital,
                dica: dicaPlataformaDigital,
                desabilitado: t,
                aoMudar: (v) {
                  rtcPlataformaDigital = v ?? false;
                  _atualizar();
                },
                idLayout: 'Emitir.marcarOperacaoAbrangidaPeloArt',
              ),
              lin(
                [
                  _listaC(
                    rtcIndDest,
                    'Destinatário é o próprio adquirente?',
                    TamanhosTributosEmissao
                        .campoDestinatarioEOProprioAdquirente,
                    travado: t,
                    aoSelecionar: (_) => _atualizar(),
                  ),
                  _listaC(
                    rtcIndOp,
                    'Indicador da operação (cIndOp)',
                    TamanhosTributosEmissao.campoIndicadorDaOperacaoCIndOp,
                    travado: t,
                    aoSelecionar: (_) {
                      _recalcularAvisosTributos();
                      _atualizar();
                    },
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.7',
              ),
              if (rtcIndDest.valor == '1')
                col(
                  [
                    lin(
                      [
                        _listaC(
                          destTipo,
                          'Tipo',
                          TamanhosTributosEmissao.campoTipoDoDestinatario,
                          travado: t,
                        ),
                        _campoC(
                          destDoc,
                          'Documento do destinatário',
                          TamanhosTributosEmissao.campoDocumentoDoDestinatario,
                          travado: t,
                        ),
                        _campoC(
                          destNome,
                          'Nome / Razão social do destinatário',
                          TamanhosTributosEmissao.campoNomeDoDestinatario,
                          travado: t,
                          maiusculas: true,
                        ),
                      ],
                      quebra: true,
                      idLayout: 'Grupo.emitir.lin.8',
                    ),
                    lin(
                      [
                        _campoC(
                          destCep,
                          'CEP',
                          TamanhosTributosEmissao.campoCEP,
                          travado: t,
                        ),
                        CampoMunicipio(
                          codigo: destMun,
                          rotulo: 'Cód. Muni. (cMun)',
                          tamanho: TamanhosTributosEmissao.campoMunicipioIBGE,
                          desabilitado: t,
                          compacto: true,
                        ),
                        _campoC(
                          destBairro,
                          'Bairro',
                          TamanhosTributosEmissao.campoBairro,
                          travado: t,
                          maiusculas: true,
                        ),
                      ],
                      quebra: true,
                      idLayout: 'Grupo.emitir.lin.9.municipio',
                    ),
                    lin(
                      [
                        _campoC(
                          destLgr,
                          'Logradouro',
                          TamanhosTributosEmissao.campoLogradouro,
                          travado: t,
                          maiusculas: true,
                        ),
                        _campoC(
                          destNro,
                          'Número',
                          TamanhosTributosEmissao.campoNumero,
                          travado: t,
                        ),
                        _campoC(
                          destCpl,
                          'Complemento',
                          TamanhosTributosEmissao.campoComplemento,
                          travado: t,
                          maiusculas: true,
                        ),
                      ],
                      quebra: true,
                      idLayout: 'Grupo.emitir.lin.9',
                    ),
                  ],
                  justa: true,
                  idLayout: 'Grupo.emitir.col.10',
                ),
              lin(
                [
                  _listaC(
                    rtcCst,
                    'Situação tributária do IBS/CBS (CST)',
                    TamanhosTributosEmissao.campoSituacaoTributariaIBSCBSCST,
                    travado: t,
                    aoSelecionar: (v) {
                      _classes(v ?? '');
                      _atualizar();
                    },
                  ),
                  _listaC(
                    rtcClasse,
                    'Classificação tributária do IBS/CBS',
                    TamanhosTributosEmissao.campoClassificacaoTributariaIBSCBS,
                    travado: t,
                    aoSelecionar: (_) {
                      _recalcularAvisosTributos();
                      _atualizar();
                    },
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.10',
              ),
              if (_explicacaoIbsCbs.isNotEmpty)
                Tx(
                  _explicacaoIbsCbs,
                  tam: Letra.apoio,
                  cor: Colors.grey.shade600,
                  largura: TamanhosTributosEmissao.rotuloExplicacaoIbsCbs.largura,
                  altura: TamanhosTributosEmissao.rotuloExplicacaoIbsCbs.altura,
                  idLayout: TamanhosTributosEmissao.rotuloExplicacaoIbsCbs.id,
                ),
              if (_compat['conhecido'] == true)
                Marcar(
                  valor: _mostrarTodosTributos,
                  rotulo: 'Mostrar todos os códigos de IBS/CBS nas listas',
                  estiloRotulo: _rotuloC,
                  dica:
                      'Inclui códigos fora das sugestões do Anexo VIII para o NBS selecionado. '
                      'Ao desmarcar, os códigos selecionados fora dessas sugestões são removidos.',
                  desabilitado: t,
                  aoMudar: (v) {
                    _mostrarTodosTributos = v == true;
                    _filtrarTributos();
                    _atualizar();
                  },
                  idLayout: 'ServicosTributos.marcarTodosOsCodigos',
                ),
              for (final aviso in _avisosTributos)
                Tx(
                  '⚠ $aviso',
                  cor: Colors.orange.shade800,
                  idLayout: 'ServicosTributos.avisoCorrelacao',
                ),
              // Locação de imóvel, condomínio e bens móveis: os mesmos blocos do cadastro.
              if (_imovel) ...extras.blocoImovel(locacao: true, travado: t, titulo: _secao),
              if (_condominio) ...[
                ...extras.blocoImovel(locacao: false, travado: t, titulo: _secao),
                ...extras.blocoCobrancas(travado: t, titulo: _secao),
              ],
              if (_bemMovel) ...extras.blocoBens(travado: t, titulo: _secao),
              divisor(),
              _secao('Cálculo próprio de PIS/COFINS'),
              if (fase2027)
                Tx(
                  'O PIS e a COFINS só vão até 28/02/2027. Nesta competência a nota sai sem eles, '
                  'e a retenção das contribuições é só da CSLL.',
                  tam: Letra.apoio,
                  cor: Colors.grey.shade600,
                  largura: TamanhosTributosEmissao.rotuloSemPisCofins.largura,
                  altura: TamanhosTributosEmissao.rotuloSemPisCofins.altura,
                  idLayout: TamanhosTributosEmissao.rotuloSemPisCofins.id,
                ),
              lin(
                [
                  _campoC(
                    pPis,
                    'PIS',
                    TamanhosTributosEmissao.campoPIS,
                    travado: t || semCalc,
                    pct: true,
                    recalcula: true,
                  ),
                  _campoC(
                    pCofins,
                    'COFINS',
                    TamanhosTributosEmissao.campoCOFINS,
                    travado: t || semCalc,
                    pct: true,
                    recalcula: true,
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.11',
              ),
              lin(
                [
                  _campoC(
                    lBase,
                    'Base (R\$)',
                    TamanhosTributosEmissao.campoBaseR,
                    travado: true,
                    leitura: true,
                  ),
                  _campoC(
                    lPis,
                    'PIS (R\$)',
                    TamanhosTributosEmissao.campoPISR,
                    travado: true,
                    leitura: true,
                  ),
                  _campoC(
                    lCofins,
                    'COFINS (R\$)',
                    TamanhosTributosEmissao.campoCOFINSR,
                    travado: true,
                    leitura: true,
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.12',
              ),
              divisor(),
              _secao('Retenções de IRRF/Contribuições Sociais'),
              lin(
                [
                  _campoC(
                    pIrrf,
                    'IRRF',
                    TamanhosTributosEmissao.campoIRRF,
                    travado: t || naoRetido,
                    pct: true,
                    recalcula: true,
                  ),
                  _campoC(
                    pCsll,
                    'CSLL',
                    TamanhosTributosEmissao.campoCSLL,
                    travado: t || naoRetido,
                    pct: true,
                    recalcula: true,
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.13',
              ),
              Marcar(
                idLayout: 'Checkbox.emitir.1',
                valor: cbContrib,
                rotulo: fase2027
                    ? 'Incluir contribuições sociais (só a CSLL)'
                    : 'Incluir contribuições sociais (PIS + COFINS + CSLL)',
                estiloRotulo: _rotuloC,
                desabilitado: t || naoRetido || (semCalc && !fase2027),
                dica: _dicaContrib,
                aoMudar: (v) {
                  cbContrib = v ?? false;
                  _recalcular();
                },
              ),
              lin(
                [
                  _campoC(
                    lIrrf,
                    'IRRF (R\$)',
                    TamanhosTributosEmissao.campoIRRFR,
                    travado: true,
                    leitura: true,
                  ),
                  _campoC(
                    lCsll,
                    'CSLL (R\$)',
                    TamanhosTributosEmissao.campoCSLLR,
                    travado: true,
                    leitura: true,
                  ),
                  _campoC(
                    lContrib,
                    'Contribuições Sociais Retidas (R\$)',
                    TamanhosTributosEmissao.campoContribuicoesSociaisRetidasR,
                    travado: true,
                    leitura: true,
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.14',
              ),
              if (_avisoRetencaoZerada != null)
                Tx(
                  _avisoRetencaoZerada!,
                  tam: Letra.apoio,
                  cor: Colors.grey.shade600,
                  idLayout: 'Texto.emitir.retencaoZerada',
                ),
              divisor(),
              _secao('Totais aproximados dos tributos'),
              lin(
                [
                  _campoC(
                    pFed,
                    'Federal',
                    TamanhosTributosEmissao.campoFederal,
                    travado: t,
                    pct: true,
                    recalcula: true,
                  ),
                  _campoC(
                    pEst,
                    'Estadual',
                    TamanhosTributosEmissao.campoEstadual,
                    travado: t,
                    pct: true,
                    recalcula: true,
                  ),
                  _campoC(
                    pMun,
                    'Municipal',
                    TamanhosTributosEmissao.campoMunicipal,
                    travado: t,
                    pct: true,
                    recalcula: true,
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.15',
              ),
              lin(
                [
                  _campoC(
                    lFed,
                    'Federal (R\$)',
                    TamanhosTributosEmissao.campoFederalR,
                    travado: true,
                    leitura: true,
                  ),
                  _campoC(
                    lEst,
                    'Estadual (R\$)',
                    TamanhosTributosEmissao.campoEstadualR,
                    travado: true,
                    leitura: true,
                  ),
                  _campoC(
                    lMun,
                    'Municipal (R\$)',
                    TamanhosTributosEmissao.campoMunicipalR,
                    travado: true,
                    leitura: true,
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.emitir.lin.16',
              ),
              Tx(
                'Endereço e identificação do cliente são editados na aba Clientes.',
                tam: Letra.apoio,
                cor: Colors.grey.shade600,
                largura: TamanhosTributosEmissao
                    .rotuloEnderecoEIdentificacaoDoClienteSaoEditadosNa
                    .largura,
                altura: TamanhosTributosEmissao
                    .rotuloEnderecoEIdentificacaoDoClienteSaoEditadosNa
                    .altura,
                idLayout: 'TamanhosTributosEmissao.rotuloEnderecoEIdentificacaoDoClienteSaoEditadosNa',
              ),
            ],
            justa: true,
            idLayout: 'Grupo.emitir.col.9',
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    extras.telaRedesenhada();
    final competenciaDesabilitada = _emitindo || _travaUi || app.ocupado;
    final dados = Ct(
      padding: const EdgeInsets.fromLTRB(0, 6, 0, 0),
      child: col(
        [
          Tx(
            'Dados da emissão',
            tam: Letra.subtitulo,
            peso: FontWeight.bold,
            largura: TamanhosEmitir.rotuloDadosDaEmissao.largura,
            altura: TamanhosEmitir.rotuloDadosDaEmissao.altura,
            idLayout: 'TamanhosEmitir.rotuloDadosDaEmissao',
          ),
          lin(
            [
              if (subst == null)
                CampoTexto(
                  controle: dataCompetencia,
                  rotulo: 'Data de competência',
                  dicaRotulo: false,
                  largura: TamanhosEmitir.campoData.largura,
                  somenteLeitura: true,
                  sufixo: BotaoIcone(
                    Icones.calendario,
                    aoClicar: _escolherCompetencia,
                    desabilitado: competenciaDesabilitada,
                    idLayout: 'Emitir.botaoIconeCalendarMonthOutlined',
                  ),
                  aoTocar: _escolherCompetencia,
                  aoEnviar: (_) => _escolherCompetencia(),
                  desabilitado: competenciaDesabilitada,
                  idLayout: 'Emitir.competencia',
                )
              else
                Tx(
                  'Competência da nota original: '
                  '${dataIsoParaBr(_imutavel('dCompet') ?? '')}',
                  idLayout: 'Emitir.competenciaOriginal',
                ),
              if (_comPagamentos)
                // Apagada o tempo todo (vale a data e a hora da transmissão); só o lápis reage,
                // e é nele a explicação: campo apagado não tem dica (regra do kit).
                CampoTexto(
                  controle: dataEmissao,
                  rotulo: 'Data de emissão',
                  dicaRotulo: false,
                  largura: TamanhosEmitir.campoData.largura,
                  somenteLeitura: true,
                  desabilitado: !_editandoDataEmissao,
                  sufixoAtivo: true,
                  sufixo: BotaoIcone(
                    Icones.editar,
                    dica: _dataEmissaoManual
                        ? 'Data de emissão escolhida à mão. Para voltar ao automático, escolha hoje.'
                        : 'Alterar a data de emissão. Automática: a data e a hora da transmissão.',
                    aoClicar: _escolherDataEmissao,
                    desabilitado: competenciaDesabilitada,
                    idLayout: 'Emitir.botaoDataEmissao',
                  ),
                  idLayout: 'Emitir.dataEmissao',
                ),
              if (_comPagamentos && _temVencimento)
                comDica(
                  'Vencimento original da cobrança nesta nota. Vem do cadastro do serviço; '
                  'mude quando o pagamento for de um vencimento anterior (em atraso).',
                  CampoTexto(
                    controle: vencOriginal,
                    rotulo: 'Vencimento original',
                    dicaRotulo: false,
                    largura: TamanhosEmitir.campoData.largura,
                    somenteLeitura: true,
                    sufixo: BotaoIcone(
                      Icones.calendario,
                      dica: 'Escolher o vencimento original',
                      aoClicar: _escolherVencimento,
                      desabilitado: competenciaDesabilitada,
                      idLayout: 'Emitir.botaoVencimentoOriginal',
                    ),
                    aoTocar: _escolherVencimento,
                    aoEnviar: (_) => _escolherVencimento(),
                    desabilitado: competenciaDesabilitada,
                    idLayout: 'Emitir.vencimentoOriginal',
                  ),
                ),
            ],
            quebra: true,
            idLayout: 'Grupo.emitir.datas',
          ),
          if (_dataEmissaoManual && _comPagamentos)
            Ct(
              cor: corAviso.withValues(alpha: .08),
              raio: BorderRadius.circular(8),
              borda: Border.all(color: corAviso.withValues(alpha: .4)),
              padding: const EdgeInsets.fromLTRB(10, 6, 6, 6),
              child: lin(
                [
                  Ico(
                    Icons.history,
                    cor: corAviso,
                    tamanho: 18,
                    idLayout: 'Emitir.avisoDataEmissao.icone',
                  ),
                  Expanded(
                    child: col(
                      [
                        Tx(
                          'Emissão com data anterior a hoje',
                          peso: FontWeight.w600,
                          cor: corAviso,
                          idLayout: 'Emitir.avisoDataEmissao.titulo',
                        ),
                        Tx(
                          'A SEFIN registra o processamento na data real. A data de emissão não '
                          'regulariza um envio fora do prazo.',
                          tam: Letra.apoio,
                          cor: corAviso,
                          idLayout: 'Emitir.avisoDataEmissao.texto',
                        ),
                      ],
                      espaco: 1,
                      idLayout: 'Grupo.emitir.avisoDataEmissao.textos',
                    ),
                  ),
                  Botao.texto(
                    'Usar hoje',
                    desabilitado: competenciaDesabilitada,
                    aoClicar: () => _usarDataEmissao(relogio()),
                    idLayout: 'Emitir.avisoDataEmissao.usarHoje',
                  ),
                ],
                espaco: 10,
                idLayout: 'Grupo.emitir.avisoDataEmissao',
              ),
            ),
          lin([
            Expanded(
              child: CampoTexto(
                controle: xDesc,
                rotulo: 'Descrição do serviço',
                variasLinhas: true,
                minLinhas: 6,
                maxLinhas: 16,
                expandir: true,
                // Só entra o que a NFS-e aceita (aspas curvas, travessão e reticências de
                // texto colado viram os simples; emoji e símbolos fora do Latin-1 saem).
                mascara: (s) =>
                    ja<String>('texto.limpar_descricao', {'valor': s}),
                largura: TamanhosEmitir.campoDescricaoDoServico.largura,
                altura: TamanhosEmitir.campoDescricaoDoServico.altura,
                idLayout: 'TamanhosEmitir.campoDescricaoDoServico',
              ),
            ),
          ], idLayout: 'Grupo.emitir.lin.17'),
          lin(
            [
              CampoTexto(
                controle: vServ,
                rotulo: 'Valor do serviço',
                largura: TamanhosEmitir.campoValorDoServico.largura,
                dica: 'R\$ 0,00',
                mascara: brlDigitos,
                desabilitado: _condominio,
                aoMudar: (_) => _recalcular(),
                altura: TamanhosEmitir.campoValorDoServico.altura,
                idLayout: 'TamanhosEmitir.campoValorDoServico',
              ),
              comDica(
                'Concedido sem condição (consta da nota): reduz a base de cálculo dos tributos.',
                CampoTexto(
                  controle: vDescInc,
                  rotulo: 'Desconto incondicionado',
                  rotuloNaBorda: 'Desconto incondic.',
                  largura: TamanhosEmitir.campoDescontoIncondicionado.largura,
                  dica: 'R\$ 0,00',
                  mascara: brlDigitos,
                  desabilitado: _condominio,
                  aoMudar: (_) => _recalcular(),
                  altura: TamanhosEmitir.campoDescontoIncondicionado.altura,
                  idLayout: 'TamanhosEmitir.campoDescontoIncondicionado',
                ),
              ),
              comDica(
                'Depende de um evento futuro (ex.: pagar em dia): não reduz a base, só o valor líquido.',
                CampoTexto(
                  controle: vDescCond,
                  rotulo: 'Desconto condicionado',
                  rotuloNaBorda: 'Desconto condic.',
                  largura: TamanhosEmitir.campoDescontoCondicionado.largura,
                  dica: 'R\$ 0,00',
                  mascara: brlDigitos,
                  desabilitado: _condominio,
                  altura: TamanhosEmitir.campoDescontoCondicionado.altura,
                  idLayout: 'TamanhosEmitir.campoDescontoCondicionado',
                ),
              ),
              if (_comPagamentos && subst == null) _botaoVinculo(),
              if (_comPagamentos && subst == null && (_vinculo?.doCredito ?? 0) > 0)
                _creditoUsado(_vinculo!.doCredito),
            ],
            quebra: true,
            idLayout: 'Grupo.emitir.lin.18',
          ),
          if (_condominio)
            Tx(
              'Condomínio: o valor e os descontos são a soma das cobranças e dos descontos do '
              'serviço (em "Mais campos do serviço / tributação", abaixo, ou no cadastro do cliente).',
              tam: Letra.apoio,
              cor: Colors.grey.shade700,
              largura:
                  TamanhosEmitir.rotuloCondominioOValorEOsDescontosSaoA.largura,
              altura:
                  TamanhosEmitir.rotuloCondominioOValorEOsDescontosSaoA.altura,
              idLayout: 'TamanhosEmitir.rotuloCondominioOValorEOsDescontosSaoA',
            ),
          // Só há o que escolher quando a nota tem desconto incondicionado.
          if (_temDescontoIncondicionado)
            Marcar(
              idLayout: 'Checkbox.emitir.2',
              valor: cbRetAbate,
              rotulo: 'Retenções (IRRF e CSLL/PIS/COFINS) calculadas sobre o valor já com o desconto incondicionado',
              dica:
                  'Marcado: a retenção sai do que vai ser pago (Lei 10.833/2003, art. 31), sem o desconto. '
                  'Desmarque se o seu cliente retém sobre o valor cheio do serviço. '
                  'O PIS/COFINS próprio sempre desconta: é o que a lei manda.',
              aoMudar: (v) {
                cbRetAbate = v ?? true;
                _recalcular();
              },
            ),
          // O cabeçalho da expansão é clicável e se pinta com o mouse em cima: a cor vem do
          // tema escopado, e o cartão transparente dá à expansão uma superfície por cima do
          // fundo onde a tinta do hover aparece.
          Sangria(
            lado: Medida.sangriaDoPainel,
            child: Theme(
              data: temaApp(realceHover: true),
              child: Card(
                elevation: 0,
                margin: EdgeInsets.zero,
                color: Colors.transparent,
                shadowColor: Colors.transparent,
                semanticContainer: true,
                borderOnForeground: true,
                child: _maisCampos(),
              ),
            ),
          ),
        ],
        espaco: 14,
        justa: true,
        idLayout: 'Grupo.emitir.col.11',
      ),
    );
    return col(
      [
        Tx(
          'Emitir NFS-e',
          tam: Letra.titulo,
          peso: FontWeight.bold,
          largura: TamanhosEmitir.rotuloEmitirNFSE.largura,
          altura: TamanhosEmitir.rotuloEmitirNFSE.altura,
          idLayout: 'TamanhosEmitir.rotuloEmitirNFSE',
        ),
        // Aviso de SUBSTITUIÇÃO: a próxima emissão carrega o grupo <subst> e cancela a nota
        // antiga por substituição.
        if (subst != null)
          Ct(
            cor: Colors.orange.shade50,
            raio: BorderRadius.circular(8),
            borda: Border.all(color: Colors.orange.shade300, width: 1),
            padding: const EdgeInsets.fromLTRB(12, 8, 12, 8),
            child: lin([
              Icon(
                Icons.swap_horizontal_circle_outlined,
                color: Colors.orange.shade800,
              ),
              Expanded(
                child: Tx(
                  _textoSubst,
                  cor: Colors.orange.shade900,
                  peso: FontWeight.w600,
                  linhas: 2,
                  largura: TamanhosEmitir.rotuloTextoSubst.largura,
                  altura: TamanhosEmitir.rotuloTextoSubst.altura,
                  idLayout: 'TamanhosEmitir.rotuloTextoSubst',
                ),
              ),
              Botao.contorno(
                'Cancelar substituição',
                icone: Icons.close,
                aoClicar: cancelarSubstituicao,
                largura: TamanhosEmitir.botaoCancelarSubstituicao.largura,
                altura: TamanhosEmitir.botaoCancelarSubstituicao.altura,
                idLayout: 'TamanhosEmitir.botaoCancelarSubstituicao',
              ),
            ], idLayout: 'Grupo.emitir.lin.19'),
          ),
        lin(
          [
            ListaSuspensa(
              estado: ddTomador,
              rotulo: 'Cliente',
              rotuloSemResultados: 'Adicionar cliente…',
              aoSemResultados: () {
                _cancelarTimer();
                _tomAnterior = null;
                ddTomador.texto = '';
                ddTomador.avisar();
                abrirCliente(app, null);
              },
              largura: TamanhosEmitir.campoClienteTomador.largura!,
              editavel: true,
              filtrar: true,
              // Ainda escrevendo não é erro: só depois de sair do campo.
              comErro: _clienteEmAberto && !ddTomador.foco.hasFocus,
              aoSelecionar: _aoEscolherCliente,
              aoFocar: _aoFocarTomador,
              aoDesfocar: _aoDesfocarTomador,
              aoTexto: _aoTextoTomador,
              altura: TamanhosEmitir.campoClienteTomador.altura,
              idLayout: 'TamanhosEmitir.campoClienteTomador',
            ),
            ListaSuspensa(
              estado: ddGrupo,
              rotulo: 'Grupo',
              largura: TamanhosEmitir.campoGrupo.largura!,
              desabilitado: app.prestador.isEmpty,
              aoSelecionar: _aoGrupo,
              altura: TamanhosEmitir.campoGrupo.altura,
              idLayout: 'TamanhosEmitir.campoGrupo',
            ),
            ListaSuspensa(
              estado: ddServico,
              rotulo: 'Serviço',
              largura: TamanhosEmitir.campoServico.largura!,
              // Os serviços da lista são do cliente anterior.
              desabilitado: _clienteEmAberto,
              aoSelecionar: (v) {
                unawaited(carregarServico(v));
                _atualizar();
              },
              altura: TamanhosEmitir.campoServico.altura,
              idLayout: 'TamanhosEmitir.campoServico',
            ),
          ],
          espaco: Medida.espacoEntreCampos,
          quebra: true,
          idLayout: 'Grupo.emitir.lin.20',
        ),
        Expanded(
          child: col([dados], rolar: true, sangria: Medida.sangriaDoPainel, idLayout: 'Grupo.emitir.col.13'),
        ),
        if (servico != null && _procuradores.isNotEmpty) ...[
          divisor(altura: 1),
          // Caixa de marcar mais baixa nesta faixa (só na vertical: o alinhamento à esquerda
          // continua o de sempre).
          Theme(
            data: Theme.of(context).copyWith(
              checkboxTheme: Theme.of(context).checkboxTheme
                  .copyWith(visualDensity: const VisualDensity(vertical: -4)),
            ),
            child: Ct(
              padding: const EdgeInsets.symmetric(vertical: 4),
              child: _linhaProcurador(),
            ),
          ),
        ],
        divisor(altura: 1),
        // Barra de ações FIXA no rodapé. "Editar dados" fica à direita e só aparece com
        // a expansão de tributos aberta.
        Ct(
          padding: const EdgeInsets.fromLTRB(0, 8, 0, 0),
          child: lin(
            [
              if (_tribTravado) ...[
                Botao.contorno(
                  'Pré-visualizar (sem enviar)',
                  icone: Icons.fact_check,
                  desabilitado: _emitindo,
                  aoClicar: aoPrevisualizar,
                  largura: TamanhosEmitir.botaoPreVisualizarSemEnviar.largura,
                  altura: TamanhosEmitir.botaoPreVisualizarSemEnviar.altura,
                  idLayout: 'TamanhosEmitir.botaoPreVisualizarSemEnviar',
                ),
                Botao(
                  'Emitir NFS-e',
                  icone: Icons.send,
                  desabilitado: _travaUi || _emitindo,
                  aoClicar: aoEmitir,
                  largura: TamanhosEmitir.botaoEmitirNFSE.largura,
                  altura: TamanhosEmitir.botaoEmitirNFSE.altura,
                  idLayout: 'TamanhosEmitir.botaoEmitirNFSE',
                ),
              ],
              if (_emitindo) anel(tamanho: 22),
              const Expanded(child: SizedBox()),
              if (!_tribAberto && _temRascunho)
                Botao.contorno(
                  'Cancelar emissão',
                  icone: Icones.excluir,
                  desabilitado: _emitindo || _travaUi || app.ocupado,
                  aoClicar: _cancelarEmissao,
                  idLayout: 'Emitir.botaoCancelarEmissao',
                ),
              if (_tribAberto)
                Botao.contorno(
                  _tribTravado ? 'Editar dados' : 'Salvar dados',
                  icone: _tribTravado ? Icones.editar : Icons.save,
                  desabilitado: _salvandoTrib,
                  aoClicar: alternarTributos,
                  largura: TamanhosEmitir
                      .botaoTribTravadoEditarTributosSalvarTributos
                      .largura,
                  altura: TamanhosEmitir
                      .botaoTribTravadoEditarTributosSalvarTributos
                      .altura,
                  idLayout: 'TamanhosEmitir.botaoTribTravadoEditarTributosSalvarTributos',
                ),
            ],
            espaco: Medida.espacoEntreCampos,
            idLayout: 'Grupo.emitir.lin.21',
          ),
        ),
      ],
      espaco: 14,
      idLayout: 'Grupo.emitir.col.12',
    );
  }
}

const danfseIndisponivel =
    'O download automático do DANFSe (PDF) foi descontinuado pela SEFIN em 03/08/2026 — '
    'não existe mais API de DANFSe para o contribuinte. O XML oficial da nota continua '
    'sendo baixado e guardado normalmente. Para obter o PDF, use a Consulta Pública com a '
    'chave de acesso.';
