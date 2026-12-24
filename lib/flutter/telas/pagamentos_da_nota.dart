/// Os pagamentos em duas abas: Recebidos (o que o cliente já pagou) e Agendados (quando ele paga o resto).
/// Numa nota, a soma das duas é sempre o valor dela; num lançamento feito à mão, o valor é essa soma. É o
/// miolo de Vincular pagamento (tela Emitir) e de Gerenciar pagamentos (Pagamentos), e a janela Dar baixa.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';
import '../kit/tabela.dart' show estiloBotaoDaLinha;
import '../tema.dart' show corCredito, corDourado, fundoDourado;
import 'conta_pagamento.dart' show corConfirmar;
import 'pagamentos_ajuda.dart';
import 'pagamentos_dados.dart';
import 'periodo.dart' show abrirDataPagamento, abrirVencimento, dataBr, dataIso;

/// As opções da lista Forma. O Crédito de cliente vem primeiro e diz quanto o cliente tem: [credito], em
/// centavos (`null` = sem essa forma, para o que entra como crédito novo).
List<Opcao> opcoesDeForma(int? credito) => [
  for (final (codigo, nome, _) in formasPagamento)
    if (codigo != tipoCredito)
      Opcao(codigo, nome)
    else if (credito != null)
      Opcao(
        codigo,
        nome,
        // O valor não se separa do "R$" na quebra da linha.
        naLista: '$nome (${credito > 0 ? reais(credito).replaceAll(' ', '\u00a0') : 'sem saldo'})',
      ),
];

/// "O cliente tem R$ 500,00 de crédito.", para quem escolheu essa forma com um valor maior.
String semCredito(int livre) => livre > 0
    ? 'O cliente tem ${reais(livre)} de crédito.'
    : 'O cliente não tem crédito para usar.';

/// Um trecho em negrito numa pergunta: o número, o valor, a data.
TextSpan emNegrito(String texto) =>
    TextSpan(text: texto, style: const TextStyle(fontWeight: FontWeight.bold));

/// Centavos do que se digitou num campo de R$ (0 se vazio).
int centavosDoCampo(String texto) {
  final d = texto.replaceAll(RegExp(r'[^0-9]'), '');
  return d.isEmpty ? 0 : (int.tryParse(d) ?? 0);
}

/// Uma linha da janela, dona dos controles: um pagamento recebido (forma, valor, data e identificador) ou
/// um agendamento (valor, vencimento e observações). Nasce aberta, com o ✓ (confirma) e a lixeira
/// (cancela); confirmada, os campos apagam e a lixeira vira o lápis, que reabre.
class LinhaPagamento {
  LinhaPagamento(
    Dialogo d, {
    String forma = 'pix',
    int valor = 0,
    String data = '',
    String texto = '',
    this.id,
    this.confirmada = false,
  }) : forma = d.suspensa(valor: forma, opcoes: opcoesDeForma(0)),
       valor = d.texto(valor > 0 ? reais(valor) : ''),
       data = d.texto(data),
       texto = d.texto(texto),
       focoValor = d.foco();

  /// O que já está gravado em Pagamentos: o pagamento recebido ou o lançamento agendado. `null` = novo.
  final int? id;
  final Suspensa forma;

  /// [data]: a do pagamento ou o vencimento. [texto]: o identificador ou as observações.
  final TextEditingController valor, data, texto;
  final FocusNode focoValor;

  /// Onde a linha está na área rolável (para trazê-la inteira à vista).
  final chave = GlobalKey();
  bool confirmada;

  /// Já foi confirmada antes e está reaberta pelo lápis.
  bool _editando = false;

  /// A pessoa mexeu nesta linha aberta.
  bool _tocada = false;

  /// Como estava antes da edição: (forma, valor, data, texto). O Esc devolve.
  (String?, String, String, String)? _antes;

  /// O agendamento gravado de que a pessoa deu baixa para este recebimento.
  int? _baixaDe;

  int get centavos => centavosDoCampo(valor.text);
  String get dataEmIso => dataIso(lerDataDoCampo(data.text));
  String get codigoDaForma => forma.valor ?? 'pix';
}

/// Uma das abas: as linhas dela, a rolagem e o botão de incluir.
class ListaPagamentos {
  ListaPagamentos._(Dialogo d, {required this.agendar})
    : focoIncluir = d.foco(),
      _rolagem = ScrollController() {
    d.aoDescartar(_rolagem.dispose);
  }
  final bool agendar;
  final linhas = <LinhaPagamento>[];
  final FocusNode focoIncluir;
  final ScrollController _rolagem;
  final _chaveIncluir = GlobalKey();

  /// Até 99 pagamentos, como o grupo gPgtoVinc da NT 009.
  static const maximo = 99;

  String get _nome => agendar ? 'agendamento' : 'pagamento';
  String get _nomeNoLog => agendar ? 'Agendamento' : 'Pagamento';

  /// Só as confirmadas contam: nos cartões, no total e no que vai para o núcleo.
  Iterable<LinhaPagamento> get confirmadas => linhas.where((l) => l.confirmada);
  LinhaPagamento? get aberta => linhas.where((l) => !l.confirmada).firstOrNull;
  int get total => confirmadas.fold(0, (a, l) => a + l.centavos);
  int _numero(LinhaPagamento l) => linhas.indexOf(l) + 1;

  /// "pagamento nº 2", como as mensagens dizem.
  String _qual(LinhaPagamento l) => '$_nome nº ${_numero(l)}';
}

/// As duas abas de uma janela [d]. "Incluir" abre uma linha já com o valor que falta; o ✓ confirma. Uma
/// linha só fica aberta por vez.
///
/// Numa nota, receber e agendar valem o mesmo para o saldo restante, e nenhum dos dois muda o outro sozinho: o
/// valor que passa do saldo fica em vermelho e não confirma, e quem abre espaço é a pessoa, no lápis ou na
/// lixeira. No lançamento feito à mão ([aMao]) não há saldo restante: o que entra ou sai muda o valor dele.
class EditorDePagamentos {
  EditorDePagamentos(
    this.app,
    this.d, {
    required this.valorNota,
    this.aMao = false,
    this.vencimentoSugerido = '',
    this.comBaixa = false,
    this.aoFechar,
  }) {
    recebidos = ListaPagamentos._(d, agendar: false);
    agendados = ListaPagamentos._(d, agendar: true);
    final antes = d.escCancelaEdicao;
    d.escCancelaEdicao = () =>
        _cancelarEdicao(recebidos) || _cancelarEdicao(agendados) || (antes?.call() ?? false);
  }
  final App app;
  final Dialogo d;

  /// Quanto as duas abas têm de somar, em centavos. No lançamento [aMao], o valor que ele tinha ao abrir.
  final int valorNota;

  /// Lançamento feito à mão: o valor é o que está recebido e agendado.
  final bool aMao;

  /// O vencimento do primeiro agendamento (AAAA-MM-DD; '' = a pessoa escolhe).
  final String vencimentoSugerido;

  /// O agendado tem "Dar baixa". Ao emitir não: o que já entrou se inclui em Recebidos.
  final bool comBaixa;

  /// A conta fechou com a linha que acabou de ser confirmada.
  final VoidCallback? aoFechar;
  late final ListaPagamentos recebidos, agendados;

  /// Sem incluir nem mexer (enquanto a janela lê a conta ou grava).
  bool parado = false;

  /// O crédito do cliente em Pagamentos, em centavos, com o que esta nota já usa dele.
  int creditoDoCliente = 0;

  /// A tela está em homologação, e este lançamento, sem nota, gasta o crédito de produção: o cartão diz.
  bool creditoDeProducao = false;
  TabController? _abas;

  /// O que está recebido e agendado.
  int get total => recebidos.total + agendados.total;

  /// O saldo restante: o que ainda não foi recebido nem agendado (negativo: passou do valor da nota). No
  /// lançamento [aMao] nunca falta nem sobra.
  int get falta => aMao ? 0 : valorNota - total;

  bool _passaDoSaldo(LinhaPagamento l) => !aMao && l.centavos > falta;

  /// O crédito que os pagamentos da janela ainda não usaram, sem contar a linha [fora].
  int creditoLivre([LinhaPagamento? fora]) => recebidos.linhas.fold(
    creditoDoCliente,
    (a, l) => l == fora || l.codigoDaForma != tipoCredito ? a : a - l.centavos,
  );

  bool _podeIncluir(ListaPagamentos lista) =>
      !parado &&
      lista.aberta == null &&
      (aMao || falta > 0) &&
      lista.linhas.length < ListaPagamentos.maximo;

  /// O agendado de que "Incluir pagamento" dá baixa num lançamento [aMao]: o de vencimento mais antigo. Sem
  /// isso, o pagamento somaria à dívida em vez de abater dela.
  LinhaPagamento? get _paraBaixar => aMao
      ? agendados.confirmadas.fold<LinhaPagamento?>(
          null,
          (a, b) => a == null || b.dataEmIso.compareTo(a.dataEmIso) < 0 ? b : a,
        )
      : null;

  /// Por que a linha não pode ser confirmada (null = pode).
  String? _problemaDe(ListaPagamentos lista, LinhaPagamento l) {
    if (l.centavos <= 0) return 'informe o valor.';
    if (_passaDoSaldo(l)) return 'o valor passa do saldo restante (${reais(math.max(0, falta))}).';
    if (!lista.agendar && l.codigoDaForma == tipoCredito && l.centavos > creditoLivre(l)) {
      final motivo = semCredito(creditoLivre(l));
      return motivo[0].toLowerCase() + motivo.substring(1);
    }
    if (l.dataEmIso.isEmpty) return lista.agendar ? 'informe o vencimento.' : 'informe a data.';
    return null;
  }

  /// Por que a janela ainda não pode gravar (null = a conta fechou). Com uma linha aberta ela não grava:
  /// um valor à vista e não confirmado ficaria de fora sem ninguém perceber.
  String? get problema {
    for (final lista in [recebidos, agendados]) {
      final l = lista.aberta;
      if (l == null) continue;
      final qual = lista._qual(l);
      final problema = _problemaDe(lista, l);
      if (problema != null) return '${qual[0].toUpperCase()}${qual.substring(1)}: $problema';
      return l._editando
          ? 'Confirme a alteração do $qual no certinho (Esc desfaz).'
          : 'Confirme o $qual no certinho para ele contar, ou cancele na lixeira.';
    }
    if (creditoLivre() < 0) {
      return '${semCredito(creditoDoCliente)} Altere ou exclua o pagamento com crédito.';
    }
    if (aMao && total == 0) {
      return 'Inclua um pagamento ou um agendamento. Para tirar o lançamento da conta, use Excluir '
          'lançamento.';
    }
    if (falta > 0) return 'Faltam ${reais(falta)}: inclua um pagamento recebido ou um agendamento.';
    if (falta < 0) {
      return 'O total passa ${reais(-falta)} do valor da nota: altere ou exclua um lançamento.';
    }
    return null;
  }

  /// Leva à linha que ficou aberta, na aba dela.
  void mostrarAberta() {
    for (final lista in [recebidos, agendados]) {
      if (lista.aberta case final l?) {
        _irPara(lista);
        app.focar(l.focoValor);
        return;
      }
    }
  }

  void _irPara(ListaPagamentos lista) {
    final i = lista.agendar ? 1 : 0;
    if (_abas?.index != i) _abas?.animateTo(i);
  }

  /// Fecha a linha aberta para outra abrir: a que ninguém mexeu volta como estava (ou sai, se é nova); a
  /// mexida espera a pessoa decidir, e a resposta é `false`.
  bool _fecharAberta() {
    for (final lista in [recebidos, agendados]) {
      final l = lista.aberta;
      if (l == null) continue;
      if (l._tocada) {
        app.toast(
          'Confirme ou cancele o ${lista._qual(l)} antes de mexer em outro.',
          erro: true,
        );
        mostrarAberta();
        return false;
      }
      l._editando ? _cancelarEdicao(lista) : lista.linhas.remove(l);
    }
    return true;
  }

  /// Botões "Incluir pagamento" e "Incluir agendamento".
  void _incluir(ListaPagamentos lista) {
    if (!_podeIncluir(lista) || !_fecharAberta()) return;
    if (!_podeIncluir(lista)) return d.atualizar();
    if (_paraBaixar case final agendado? when !lista.agendar) return _darBaixa(agendado);
    final anterior = lista.linhas.lastOrNull?.codigoDaForma;
    final l = LinhaPagamento(
      d,
      forma: anterior == null || anterior == tipoCredito ? 'pix' : anterior,
      valor: falta,
      data: lista.agendar
          ? _vencimentoNovo()
          : dataBr(DateUtils.dateOnly(DateTime.now())),
    );
    l.forma.opcoes = opcoesDeForma(math.max(0, creditoLivre()));
    lista.linhas.add(l);
    registrar('${lista._nomeNoLog} ${lista.linhas.length} aberto na janela.');
    app.focar(l.focoValor);
    _mostrar(l.chave);
    d.atualizar();
  }

  /// O vencimento sugerido; do segundo em diante, um mês depois do anterior.
  String _vencimentoNovo() {
    final ultimo = agendados.linhas.lastOrNull;
    if (ultimo == null) return dataIsoParaBr(vencimentoSugerido);
    final primeiro = lerDataDoCampo(agendados.linhas.first.data.text);
    final dia = lerDataDoCampo(ultimo.data.text);
    return dia == null || primeiro == null ? '' : dataBr(mesSeguinte(dia, dia: primeiro.day));
  }

  void _confirmar(ListaPagamentos lista, LinhaPagamento l) {
    if (l.confirmada || parado) return;
    if (_problemaDe(lista, l) != null) {
      // Só falta o vencimento: o Enter no valor já abre o calendário.
      if (l.centavos > 0 && !_passaDoSaldo(l) && l.dataEmIso.isEmpty) {
        _escolherData(lista, l);
      }
      return;
    }
    final editada = l._editando;
    l
      ..confirmada = true
      .._editando = false
      .._tocada = false
      .._antes = null;
    registrar(
      '${lista._nomeNoLog} ${lista._numero(l)} ${editada ? 'alterado' : 'confirmado'} na janela: '
      '${lista.agendar ? '' : '${rotuloForma(l.codigoDaForma)} '}${reais(l.centavos)} '
      '${lista.agendar ? 'para' : 'em'} ${l.data.text}.',
    );
    if (!aMao && _podeIncluir(lista)) {
      // Falta algo: o botão de incluir outro fica à vista e com o foco (Enter já abre a linha).
      app.focar(lista.focoIncluir);
      _mostrar(lista._chaveIncluir);
    } else if (falta == 0) {
      aoFechar?.call();
    }
    d.atualizar();
  }

  void _escolherData(ListaPagamentos lista, LinhaPagamento l) {
    void usar(DateTime dia) {
      l.data.text = dataBr(dia);
      l._tocada = true;
      d.atualizar();
    }

    final atual = lerDataDoCampo(l.data.text);
    lista.agendar
        ? abrirVencimento(app, atual, usar, titulo: 'Vencimento')
        : abrirDataPagamento(app, atual, usar);
  }

  /// Lápis: reabre uma linha confirmada.
  void _editar(ListaPagamentos lista, LinhaPagamento l) {
    if (!l.confirmada || parado || !_fecharAberta()) return;
    l
      .._antes = (l.forma.valor, l.valor.text, l.data.text, l.texto.text)
      ..confirmada = false
      .._editando = true
      .._tocada = false
      ..forma.opcoes = opcoesDeForma(math.max(0, creditoLivre(l)));
    registrar('${lista._nomeNoLog} ${lista._numero(l)} em edição na janela.');
    app.focar(l.focoValor);
    _mostrar(l.chave);
    d.atualizar();
  }

  /// Esc com uma linha aberta: a edição volta como estava; a linha nova sai. Devolve se havia o que
  /// desfazer.
  bool _cancelarEdicao(ListaPagamentos lista) {
    final l = lista.aberta;
    if (l == null) return false;
    final antes = l._antes;
    if (!l._editando || antes == null) {
      _cancelarNova(lista, l);
      return true;
    }
    final (forma, valor, data, texto) = antes;
    l.forma.por(forma);
    l.forma.avisar();
    l.valor.text = valor;
    l.data.text = data;
    l.texto.text = texto;
    l
      .._antes = null
      ..confirmada = true
      .._editando = false
      .._tocada = false;
    registrar('Edição do ${lista._qual(l)} desfeita.');
    d.atualizar();
    return true;
  }

  void _cancelarNova(ListaPagamentos lista, LinhaPagamento l) {
    registrar('${lista._nomeNoLog} ${lista._numero(l)} cancelado antes de confirmar.');
    lista.linhas.remove(l);
    app.focar(lista.focoIncluir);
    d.atualizar();
  }

  /// Lixeira: a linha nova sai na hora (é o "cancelar"); a que já foi confirmada pergunta antes.
  void _excluir(ListaPagamentos lista, LinhaPagamento l) {
    final i = lista.linhas.indexOf(l);
    if (i < 0 || parado) return;
    if (!l.confirmada && !l._editando) return _cancelarNova(lista, l);
    final (forma, valor, data, _) =
        l._antes ?? (l.forma.valor, l.valor.text, l.data.text, l.texto.text);
    final numero = emNegrito('nº ${i + 1}');
    late final Dialogo pergunta;
    pergunta = Dialogo(
      titulo: (_) => app.tituloComX(
        lin(
          [
            const Ico(Icones.excluir, idLayout: 'VincularPagamento.excluir.icone'),
            Flexible(child: textoTitulo('Excluir ${lista._nome}')),
          ],
          idLayout: 'Grupo.vincularPagamento.excluir.titulo',
        ),
      ),
      largura: TamanhosVincularPagamento.excluir.largura,
      conteudo: (_) => col(
        [
          Tx(
            'Excluir o ${lista._nome} ',
            trechos: [
              numero,
              const TextSpan(text: ', de '),
              emNegrito(valor),
              if (lista.agendar) ...[
                const TextSpan(text: ' para '),
                emNegrito(data),
                const TextSpan(text: '?'),
              ] else ...[
                TextSpan(text: ' (${rotuloForma(forma ?? '')}, '),
                emNegrito(data),
                const TextSpan(text: ')?'),
              ],
            ],
            idLayout: 'VincularPagamento.excluir.texto',
          ),
          if (aMao && !lista.agendar)
            const Tx(
              'O valor do lançamento diminui. Se o cliente ainda deve, inclua um agendamento.',
              idLayout: 'VincularPagamento.excluir.aviso',
            ),
        ],
        justa: true,
        idLayout: 'Grupo.vincularPagamento.excluir',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(pergunta),
          idLayout: 'VincularPagamento.excluir.cancelar',
        ),
        Botao(
          'Excluir',
          icone: Icones.excluir,
          // Como o Excluir das outras janelas: texto branco sobre vermelho.
          cor: Colors.white,
          fundo: Colors.red.shade700,
          aoClicar: () {
            app.fecharEsta(pergunta);
            if (!lista.linhas.remove(l)) return;
            registrar('${lista._nomeNoLog} excluído da janela: $valor.');
            d.atualizar();
          },
          idLayout: 'VincularPagamento.excluir.confirmar',
        ),
      ],
      idLayout: 'Janela.vincularPagamento.excluir',
    );
    app.mostrarDialogo(pergunta);
  }

  /// "Dar baixa" num agendado: vai para Recebidos; a parte que não entrou continua agendada.
  void _darBaixa(LinhaPagamento l) {
    if (!l.confirmada || parado || !_fecharAberta()) return;
    abrirDarBaixa(
      app,
      aberto: (vencimento: l.dataEmIso, saldo: l.centavos),
      credito: math.max(0, creditoLivre()),
      aoConfirmar: (b) async {
        final resto = l.centavos - b.valor;
        recebidos.linhas.add(
          LinhaPagamento(
            d,
            forma: b.forma,
            valor: b.valor,
            data: dataIsoParaBr(b.data),
            texto: b.idTransacao,
            confirmada: true,
          ).._baixaDe = l.id,
        );
        resto > 0 ? l.valor.text = reais(resto) : agendados.linhas.remove(l);
        registrar(
          '${reais(b.valor)} do vencimento ${l.data.text} passaram para Recebidos; '
          '${resto > 0 ? 'continuam agendados ${reais(resto)}' : 'nada mais agendado nele'}.',
        );
        app.toast(
          '${reais(b.valor)} passaram para Recebidos.'
          '${resto > 0 ? ' ${reais(resto)} continuam agendados.' : ''} Clique em Salvar para gravar.',
        );
        d.atualizar();
        return true;
      },
    );
  }

  /// Traz a linha (ou o botão) inteira à vista. Dois quadros: a linha nova só existe depois do
  /// primeiro, e o foco do campo também mexe na rolagem.
  void _mostrar(GlobalKey chave) {
    void mostrar() {
      final c = chave.currentContext;
      if (!d.aberto || c == null) return;
      Scrollable.ensureVisible(c, alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd);
      Scrollable.ensureVisible(c, alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtStart);
    }

    final quadros = WidgetsBinding.instance;
    quadros.addPostFrameCallback((_) {
      mostrar();
      quadros.addPostFrameCallback((_) => mostrar());
      quadros.scheduleFrame();
    });
    quadros.scheduleFrame();
  }

  // ---- o que vai para o núcleo ------------------------------------------------------------ //

  List<Map<String, Object?>> get recebidosParaNucleo => [
    for (final l in recebidos.confirmadas)
      {
        'id': ?l.id,
        'baixa_de': ?l._baixaDe,
        'data': l.dataEmIso,
        'forma': l.codigoDaForma,
        'valor': l.centavos,
        'id_transacao': l.texto.text.trim(),
      },
  ];

  List<Map<String, Object?>> get agendadosParaNucleo => [
    for (final l in agendados.confirmadas)
      {
        'id': ?l.id,
        'valor': l.centavos,
        'vencimento': l.dataEmIso,
        'observacao': l.texto.text.trim(),
      },
  ];

  // ---- desenho ---------------------------------------------------------------------------- //

  static const _linhasSemCrescer = 3;
  static const _passoDaLinha = Medida.campo + Medida.espacoEntreLinhas;

  /// Cresce com a aba mais cheia, até um limite: trocar de aba não mexe no tamanho da janela.
  double get _altura {
    final linhas = math.max(recebidos.linhas.length, agendados.linhas.length);
    return (TamanhosVincularPagamento.alturaConteudo + (linhas - _linhasSemCrescer) * _passoDaLinha)
        .clamp(TamanhosVincularPagamento.alturaConteudo, TamanhosVincularPagamento.alturaMaxima)
        .toDouble();
  }

  /// O miolo da janela: numa nota, o aviso de que é só controle; os cartões (o valor, com o [rodape] e a [dica]
  /// dele, o que já entrou, o saldo restante ou o agendado, e o crédito do cliente), a linha [situa] (com a
  /// dica [situaPorExtenso]) e as duas abas.
  Widget conteudo(
    BuildContext context, {
    required String rodape,
    String? dica,
    required String situa,
    required String situaPorExtenso,
  }) {
    final cores = Theme.of(context).colorScheme;
    return SizedBox(
      height: _altura,
      child: col(
        [
          if (!aMao) _avisoDeControle(),
          lin(
            [
              cartaoDeValor(
                context,
                'nota',
                aMao ? 'Valor do lançamento' : 'Valor da nota',
                reais(aMao ? total : valorNota),
                cores.primary,
                rodape,
                dica: dica,
              ),
              _cartaoRecebido(context),
              aMao ? _cartaoAgendado(context) : _cartaoRestante(context),
              _cartaoDoCredito(context),
            ],
            idLayout: 'Grupo.vincularPagamento.cartoes',
          ),
          Tx(
            situa,
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            linhas: 1,
            corte: TextOverflow.ellipsis,
            dica: situaPorExtenso,
            idLayout: 'VincularPagamento.cliente',
          ),
          Expanded(
            child: Abas(
              rotulos: const [('Recebidos', Icones.recebido), ('Agendados', Icones.agendado)],
              iconeAoLado: true,
              aoCriar: (c) => _abas = c,
              paineis: [_painel(context, recebidos), _painel(context, agendados)],
              idLayout: 'VincularPagamento.abas',
            ),
          ),
        ],
        idLayout: 'Grupo.vincularPagamento.col',
      ),
    );
  }

  /// Vale em toda janela que vincula pagamento a uma nota, até a NFS-e ter layout oficial para ele.
  Widget _avisoDeControle() => Ct(
    cor: corAviso.withValues(alpha: .08),
    raio: BorderRadius.circular(8),
    borda: Border.all(color: corAviso.withValues(alpha: .4)),
    padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
    child: lin(
      [
        Ico(Icons.info_outline, cor: corAviso, tamanho: 18, idLayout: 'VincularPagamento.aviso.icone'),
        Expanded(
          child: Tx(
            'Por enquanto, só para o seu controle: o pagamento ainda não sai na NFS-e, até existir um '
            'layout oficial.',
            tam: Letra.apoio,
            peso: FontWeight.w600,
            cor: corAviso,
            idLayout: 'VincularPagamento.aviso',
          ),
        ),
      ],
      espaco: 8,
      idLayout: 'Grupo.vincularPagamento.aviso',
    ),
  );

  Widget _cartaoRecebido(BuildContext context) {
    final n = recebidos.confirmadas.length;
    return cartaoDeValor(
      context,
      'recebido',
      'Já recebido',
      reais(recebidos.total),
      n == 0 ? Theme.of(context).colorScheme.onSurfaceVariant : corConfirmar,
      switch (n) {
        0 => 'Nenhum pagamento confirmado',
        1 => '1 pagamento confirmado',
        _ => '$n pagamentos confirmados',
      },
    );
  }

  /// Até quanto se pode incluir, em qualquer das abas; o rodapé diz quanto já está agendado.
  Widget _cartaoRestante(BuildContext context) => cartaoDeValor(
    context,
    'restante',
    'Saldo restante',
    reais(falta),
    falta < 0
        ? Theme.of(context).colorScheme.error
        : falta == 0
        ? corConfirmar
        : corAviso,
    falta < 0
        ? 'Passa do valor da nota'
        : agendados.total > 0
        ? 'Agendado: ${reais(agendados.total)}'
        : falta == 0
        ? 'Tudo recebido'
        : 'Nada agendado',
  );

  /// O que o cliente ainda deve num lançamento feito à mão.
  Widget _cartaoAgendado(BuildContext context) {
    final n = agendados.confirmadas.length;
    return cartaoDeValor(
      context,
      'agendado',
      'Agendado',
      reais(agendados.total),
      n == 0 ? Theme.of(context).colorScheme.onSurfaceVariant : corAviso,
      switch (n) {
        0 => 'Nada agendado',
        1 => '1 agendamento',
        _ => '$n agendamentos',
      },
    );
  }

  /// O que o cliente ainda tem de crédito, já sem o que está confirmado nesta janela.
  Widget _cartaoDoCredito(BuildContext context) {
    final usado = recebidos.confirmadas
        .where((l) => l.codigoDaForma == tipoCredito)
        .fold(0, (a, l) => a + l.centavos);
    return cartaoDoCredito(
      context,
      'credito',
      math.max(0, creditoDoCliente - usado),
      usado: usado,
      onde: aMao ? 'neste lançamento' : 'nesta nota',
      deProducao: creditoDeProducao,
    );
  }

  Widget _painel(BuildContext context, ListaPagamentos lista) {
    final cores = Theme.of(context).colorScheme;
    final id = lista.agendar ? 'agendados' : 'recebidos';
    Widget nota(String texto, String chave) => Tx(
      texto,
      tam: Letra.apoio,
      cor: cores.onSurfaceVariant,
      idLayout: 'VincularPagamento.$id.$chave',
    );
    // Por que não dá para incluir mais, ou de que vencimento o pagamento dá baixa, dito ao lado do botão.
    final explicacao = parado || falta > 0
        ? ''
        : !aMao
        ? comBaixa && !lista.agendar && agendados.confirmadas.isNotEmpty
              ? 'Não há saldo restante. Se o cliente pagou um agendamento, use Dar baixa em Agendados.'
              : 'Não há saldo restante. Para incluir outro, altere ou exclua um pagamento ou um agendamento.'
        : _paraBaixar == null || lista.agendar
        ? ''
        : 'Dá baixa no vencimento mais antigo, ${_paraBaixar!.data.text}. Para outro, use Dar baixa em '
              'Agendados.';
    // O que não tem número começa onde começa o primeiro campo das linhas.
    Widget recuo(Widget filho) => Padding(
      padding: const EdgeInsets.only(
        left: TamanhosVincularPagamento.numero + Medida.espacoEntreCampos,
      ),
      child: filho,
    );
    return Padding(
      padding: const EdgeInsets.only(top: Medida.espacoEntreLinhas),
      child: Rolagem(
        folgaDaBarra: true,
        controle: lista._rolagem,
        child: col(
          [
            Tx(
              lista.agendar ? 'Pagamentos agendados' : 'Pagamentos já recebidos',
              tam: Letra.subtitulo,
              peso: FontWeight.bold,
              idLayout: 'Grupo.vincularPagamento.$id.titulo',
            ),
            if (lista.linhas.isEmpty)
              recuo(
                nota(lista.agendar ? 'Nada agendado.' : 'Nenhum pagamento recebido ainda.', 'vazio'),
              ),
            for (final l in lista.linhas)
              KeyedSubtree(key: l.chave, child: _linha(context, lista, l)),
            if (lista.aberta == null)
              KeyedSubtree(
                key: lista._chaveIncluir,
                child: recuo(
                  lin(
                    [
                      Botao.contorno(
                        lista.agendar ? 'Incluir agendamento' : 'Incluir pagamento',
                        icone: Icones.incluir,
                        foco: lista.focoIncluir,
                        desabilitado: !_podeIncluir(lista),
                        aoClicar: () => _incluir(lista),
                        idLayout: 'VincularPagamento.botaoIncluir',
                      ),
                      if (explicacao.isNotEmpty) Expanded(child: nota(explicacao, 'explicacao')),
                    ],
                    idLayout: 'Grupo.vincularPagamento.incluir',
                  ),
                ),
              ),
          ],
          justa: true,
          idLayout: 'Grupo.vincularPagamento.$id',
        ),
      ),
    );
  }

  /// A linha [l] da [lista], com o número: aberta, o ✓ confirma (o Enter no valor também) e a lixeira
  /// cancela ou exclui; confirmada, os campos apagam e o lápis, no lugar da lixeira, reabre. Com [comBaixa],
  /// o agendado confirmado também tem "Dar baixa".
  Widget _linha(BuildContext context, ListaPagamentos lista, LinhaPagamento l) {
    final cores = Theme.of(context).colorScheme;
    final agendar = lista.agendar;
    final travada = l.confirmada;
    void mexeu() {
      l._tocada = true;
      d.atualizar();
    }

    BotaoIcone acao(
      IconData icone,
      String dica,
      VoidCallback aoClicar,
      String id, {
      Color? cor,
      bool desabilitado = false,
    }) => BotaoIcone(
      icone,
      dica: dica,
      cor: cor,
      largura: Medida.botaoDaLinha,
      altura: Medida.botaoDaLinha,
      tamanho: Medida.iconeDaLinha,
      estilo: estiloBotaoDaLinha,
      desabilitado: desabilitado || parado,
      aoClicar: aoClicar,
      idLayout: 'VincularPagamento.$id',
    );
    final nome = lista._nome;
    final pronta = !travada && _problemaDe(lista, l) == null;
    final faltaCredito =
        !travada && !agendar && l.codigoDaForma == tipoCredito && l.centavos > creditoLivre(l);
    final campos = lin(
      [
        Ct(
          largura: TamanhosVincularPagamento.numero,
          altura: TamanhosVincularPagamento.numero,
          alinhar: Alignment.center,
          cor: !travada
              ? cores.primary
              : agendar
              ? corAviso
              : corConfirmar,
          raio: BorderRadius.circular(TamanhosVincularPagamento.numero / 2),
          child: Tx(
            '${lista._numero(l)}',
            tam: Letra.apoio,
            peso: FontWeight.w700,
            cor: cores.onPrimary,
            idLayout: 'VincularPagamento.numero',
          ),
        ),
        if (!agendar)
          ListaSuspensa(
            estado: l.forma,
            rotulo: 'Forma',
            largura: TamanhosVincularPagamento.forma.largura!,
            buscar: false,
            denso: true,
            desabilitado: travada,
            comErro: faltaCredito,
            aoSelecionar: (_) => mexeu(),
            idLayout: TamanhosVincularPagamento.forma.id,
          ),
        CampoTexto(
          controle: l.valor,
          rotulo: 'Valor (R\$)',
          dica: 'R\$ 0,00',
          mascara: brlDigitos,
          denso: true,
          largura: TamanhosVincularPagamento.valor.largura,
          desabilitado: travada,
          comErro: faltaCredito || (!travada && _passaDoSaldo(l)),
          foco: l.focoValor,
          selecionarAoFocar: true,
          aoMudar: (_) => mexeu(),
          aoEnviar: (_) => _confirmar(lista, l),
          idLayout: TamanhosVincularPagamento.valor.id,
        ),
        CampoTexto(
          controle: l.data,
          rotulo: agendar ? 'Vencimento' : 'Data do pagamento',
          somenteLeitura: true,
          denso: true,
          largura: TamanhosVincularPagamento.data.largura,
          desabilitado: travada,
          aoTocar: () => _escolherData(lista, l),
          sufixo: BotaoIcone(
            Icones.calendario,
            dica: agendar ? 'Escolher o vencimento' : 'Escolher a data do pagamento',
            aoClicar: () => _escolherData(lista, l),
            desabilitado: travada,
            idLayout: 'VincularPagamento.botaoData',
          ),
          idLayout: TamanhosVincularPagamento.data.id,
        ),
        Expanded(
          child: CampoTexto(
            controle: l.texto,
            rotulo: agendar ? 'Observações (opcional)' : 'Identificador da transação (opcional)',
            dica: agendar ? null : 'Ex.: o código do Pix',
            maximo: agendar ? 500 : 35,
            ocultarContador: true,
            denso: true,
            expandir: true,
            desabilitado: travada,
            aoMudar: (_) => mexeu(),
            aoEnviar: (_) => _confirmar(lista, l),
            idLayout: agendar
                ? 'VincularPagamento.observacoes'
                : 'VincularPagamento.identificador',
          ),
        ),
        lin(
          [
            if (!travada)
              acao(
                Icones.confirmar,
                'Confirmar este $nome',
                () => _confirmar(lista, l),
                'botaoConfirmar',
                cor: pronta ? corConfirmar : null,
                desabilitado: !pronta,
              )
            else if (agendar && comBaixa)
              acao(Icones.recebido, 'Dar baixa', () => _darBaixa(l), 'botaoBaixa', cor: corConfirmar),
            // O mesmo lugar: lápis na linha confirmada, lixeira na aberta.
            if (travada)
              acao(Icones.editar, 'Editar este $nome', () => _editar(lista, l), 'botaoEditar')
            else
              acao(
                Icones.excluir,
                l._editando ? 'Excluir este $nome' : 'Cancelar este $nome',
                () => _excluir(lista, l),
                'botaoExcluir',
              ),
          ],
          espaco: 0,
          justa: true,
          idLayout: 'Grupo.vincularPagamento.acoes',
        ),
      ],
      idLayout: 'Grupo.vincularPagamento.campos',
    );
    // A estrutura não muda com o aviso: o campo que a pessoa está digitando não perde o foco.
    return col(
      [
        campos,
        if (faltaCredito)
          Tx(
            semCredito(creditoLivre(l)),
            tam: Letra.apoio,
            cor: cores.error,
            idLayout: 'VincularPagamento.semCredito',
          ),
      ],
      espaco: 4,
      justa: true,
      idLayout: 'Grupo.vincularPagamento.linha',
    );
  }
}

/// O título de uma janela de pagamentos, com a ajuda ao lado.
Widget tituloDePagamentos(App app, String titulo) => app.tituloComX(
  lin(
    [
      const Ico(Icons.payments_outlined, idLayout: 'VincularPagamento.icone'),
      Flexible(child: textoTitulo(titulo)),
      BotaoIcone(
        Icones.ajuda,
        dica: 'Como funcionam as contas e os pagamentos',
        largura: Medida.botaoDaLinha,
        altura: Medida.botaoDaLinha,
        tamanho: Medida.iconeDaLinha,
        estilo: estiloBotaoDaLinha,
        aoClicar: () => abrirComoFuncionaPagamentos(app),
        idLayout: 'VincularPagamento.botaoAjuda',
      ),
    ],
    idLayout: 'Grupo.vincularPagamento.titulo',
  ),
);

/// "Cancelar" e "Salvar" de uma janela de pagamentos.
List<Widget> acoesDePagamentos({
  required VoidCallback aoCancelar,
  required VoidCallback aoSalvar,
  required FocusNode focoSalvar,
  required bool ocupada,
}) => [
  Botao.texto('Cancelar', aoClicar: aoCancelar, idLayout: 'VincularPagamento.botaoCancelar'),
  Botao(
    'Salvar',
    icone: Icones.confirmar,
    foco: focoSalvar,
    desabilitado: ocupada,
    aoClicar: aoSalvar,
    idLayout: 'VincularPagamento.botaoSalvar',
  ),
];

/// O cartão do crédito do cliente, com o porquinho. [usado]: quanto a janela já usa dele, e [onde].
/// [reservado]: quanto está separado para notas em emissão. [deProducao]: a tela mostra homologação, e o
/// crédito em uso é o de produção.
Widget cartaoDoCredito(
  BuildContext context,
  String id,
  int disponivel, {
  int usado = 0,
  String onde = 'nesta nota',
  int reservado = 0,
  bool deProducao = false,
}) => cartaoDeValor(
      context,
      id,
      'Crédito de cliente',
      reais(disponivel),
      disponivel > 0 ? corCredito : Theme.of(context).colorScheme.onSurfaceVariant,
      usado > 0
          ? 'Usado $onde: ${reais(usado)}'
          : reservado > 0
          ? 'Mais ${reais(reservado)} reservados para uma nota que está sendo emitida'
          : disponivel > 0
          ? 'Disponível ${deProducao ? 'em produção' : 'para usar'}'
          : 'Nenhum crédito${deProducao ? ' em produção' : ''}',
      icone: Icones.credito,
      dourado: disponivel > 0,
    );

/// Cartão de valor (Valor da nota, Já recebido…), como os da tela de pagamento do PDV. [icone]: ao lado do
/// título. [dourado]: o cliente tem crédito.
Widget cartaoDeValor(
  BuildContext context,
  String id,
  String titulo,
  String valor,
  Color cor,
  String rodape, {
  String? dica,
  IconData? icone,
  bool dourado = false,
}) {
  final cores = Theme.of(context).colorScheme;
  return Expanded(
    child: Ct(
      cor: dourado ? null : cor.withValues(alpha: .08),
      gradiente: dourado ? fundoDourado : null,
      raio: BorderRadius.circular(10),
      borda: Border.all(color: dourado ? corDourado : cor.withValues(alpha: .35)),
      padding: const EdgeInsets.fromLTRB(12, 8, 12, 8),
      child: col(
        [
          lin(
            [
              if (icone != null)
                Ico(
                  icone,
                  tamanho: 16,
                  cor: dourado ? corDourado : cor,
                  idLayout: 'VincularPagamento.$id.icone',
                ),
              Flexible(
                child: Tx(
                  titulo,
                  tam: Letra.apoio,
                  peso: FontWeight.w600,
                  cor: cor,
                  linhas: 1,
                  corte: TextOverflow.ellipsis,
                  idLayout: 'VincularPagamento.$id.titulo',
                ),
              ),
            ],
            espaco: 6,
            justa: true,
            idLayout: 'Grupo.vincularPagamento.cartao.$id.titulo',
          ),
          Tx(
            valor,
            tam: 20,
            peso: FontWeight.w700,
            cor: cor,
            idLayout: 'VincularPagamento.$id.valor',
          ),
          Tx(
            rodape,
            tam: Letra.apoio,
            cor: dourado ? corCredito : cores.onSurfaceVariant,
            linhas: 1,
            corte: TextOverflow.ellipsis,
            dica: dica ?? rodape,
            idLayout: 'VincularPagamento.$id.rodape',
          ),
        ],
        espaco: 2,
        idLayout: 'Grupo.vincularPagamento.cartao.$id',
      ),
    ),
  );
}

// ---- dar baixa ------------------------------------------------------------------------------ //

/// Um vencimento em aberto (AAAA-MM-DD) e o que falta receber dele, em centavos.
typedef VencimentoAberto = ({String vencimento, int saldo});

/// O que a janela Dar baixa devolve: quanto, como e quando.
typedef Baixa = ({int valor, String forma, String data, String idTransacao});

/// Dar baixa: o cliente pagou o que está em [aberto], inteiro ou em parte. [credito]: o que ele tem de
/// crédito. A janela fecha quando [aoConfirmar] devolve `true`.
void abrirDarBaixa(
  App app, {
  required VencimentoAberto aberto,
  required int credito,
  required Future<bool> Function(Baixa baixa) aoConfirmar,
}) {
  late final Dialogo d;
  late final Suspensa ddForma;
  late final TextEditingController valor, data, identificador;
  late final FocusNode focoValor;
  var enviando = false;
  final erros = <String>{};

  String? conferir() {
    final centavos = centavosDoCampo(valor.text);
    final saldo = aberto.saldo;
    final achados = [
      if (centavos <= 0)
        ('valor', 'Informe o valor.')
      else if (centavos > saldo)
        ('valor', 'O valor passa do que falta receber (${reais(saldo)}).')
      else if (ddForma.valor == tipoCredito && centavos > credito)
        ('valor', semCredito(credito)),
      if (lerDataDoCampo(data.text) == null) ('data', 'Informe a data do pagamento.'),
    ];
    erros
      ..clear()
      ..addAll([for (final (campo, _) in achados) campo]);
    return achados.firstOrNull?.$2;
  }

  Future<void> confirmar() async {
    if (enviando) return;
    final problema = conferir();
    if (problema != null) {
      d.atualizar();
      registrar('Dar baixa: recusada na tela: $problema (${erros.join(', ')}).');
      app.toast(problema, erro: true);
      if (erros.contains('valor')) app.focar(focoValor);
      return;
    }
    enviando = true;
    d.atualizar();
    final feito = await aoConfirmar((
      valor: centavosDoCampo(valor.text),
      forma: ddForma.valor ?? 'pix',
      data: dataIso(lerDataDoCampo(data.text)),
      idTransacao: identificador.text.trim(),
    ));
    if (feito) {
      app.fecharEsta(d);
    } else {
      enviando = false;
      d.atualizar();
    }
  }

  void corrigiu(String campo) {
    erros.remove(campo);
    d.atualizar(); // o que continua agendado também acompanha o valor
  }

  void escolherData() => abrirDataPagamento(app, lerDataDoCampo(data.text), (dia) {
    data.text = dataBr(dia);
    corrigiu('data');
  });

  final largura = TamanhosPagamentos.janelaLancamento.largura!;
  d = Dialogo(
    titulo: (_) => app.tituloComX(
      lin(
        [
          const Ico(Icones.recebido, idLayout: 'DarBaixa.icone'),
          Flexible(child: textoTitulo('Dar baixa')),
        ],
        idLayout: 'Grupo.darBaixa.titulo',
      ),
    ),
    largura: largura,
    conteudo: (context) {
      final cores = Theme.of(context).colorScheme;
      final centavos = centavosDoCampo(valor.text);
      final resto = aberto.saldo - centavos;
      final faltaCredito = ddForma.valor == tipoCredito && centavos > credito;
      final dia = dataIsoParaBr(aberto.vencimento);
      Widget resultado(String texto, {Color? cor}) => Tx(
        texto,
        tam: Letra.apoio,
        cor: cor ?? cores.onSurfaceVariant,
        idLayout: 'DarBaixa.resto',
      );
      return col(
        [
          Tx(
            'Em aberto: ${reais(aberto.saldo)}, com vencimento em $dia.',
            idLayout: 'DarBaixa.aberto',
          ),
          lin(
            [
              CampoTexto(
                controle: valor,
                rotulo: 'Valor (R\$)',
                dica: 'R\$ 0,00',
                mascara: brlDigitos,
                largura: TamanhosPagamentos.contaValor.largura,
                foco: focoValor,
                selecionarAoFocar: true,
                desabilitado: enviando,
                comErro: erros.contains('valor') || resto < 0 || faltaCredito,
                aoMudar: (_) => corrigiu('valor'),
                aoEnviar: (_) => unawaited(confirmar()),
                idLayout: TamanhosPagamentos.contaValor.id,
              ),
              CampoTexto(
                controle: data,
                rotulo: 'Data do pagamento',
                somenteLeitura: true,
                largura: TamanhosPagamentos.contaVencimento.largura,
                desabilitado: enviando,
                comErro: erros.contains('data'),
                aoTocar: escolherData,
                sufixo: BotaoIcone(
                  Icones.calendario,
                  dica: 'Escolher a data do pagamento',
                  desabilitado: enviando,
                  aoClicar: escolherData,
                  idLayout: 'DarBaixa.botaoData',
                ),
                idLayout: TamanhosPagamentos.contaVencimento.id,
              ),
              ListaSuspensa(
                estado: ddForma,
                rotulo: 'Forma',
                largura: TamanhosPagamentos.lancamentoForma.largura!,
                buscar: false,
                desabilitado: enviando,
                comErro: faltaCredito,
                aoSelecionar: (_) => corrigiu('valor'),
                idLayout: TamanhosPagamentos.lancamentoForma.id,
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.darBaixa.campos',
          ),
          CampoTexto(
            controle: identificador,
            rotulo: 'Identificador da transação (opcional)',
            dica: 'Ex.: o código do Pix',
            largura: largura,
            maximo: 35,
            ocultarContador: true,
            desabilitado: enviando,
            aoEnviar: (_) => unawaited(confirmar()),
            idLayout: 'DarBaixa.identificador',
          ),
          faltaCredito
              ? resultado(semCredito(credito), cor: cores.error)
              : resto > 0
              ? resultado('Baixa parcial: ${reais(resto)} continuam agendados para $dia.')
              : resto < 0
              ? resultado('O valor passa ${reais(-resto)} do que falta receber.', cor: cores.error)
              : resultado('Nada mais fica em aberto neste vencimento.'),
        ],
        justa: true,
        idLayout: 'Grupo.darBaixa',
      );
    },
    acoes: (_) => [
      Botao.texto('Cancelar', aoClicar: () => app.fecharEsta(d), idLayout: 'DarBaixa.cancelar'),
      Botao(
        'Dar baixa',
        icone: Icones.confirmar,
        desabilitado: enviando,
        aoClicar: confirmar,
        idLayout: 'DarBaixa.confirmar',
      ),
    ],
    idLayout: 'Janela.darBaixa',
  );
  ddForma = d.suspensa(valor: 'pix', opcoes: opcoesDeForma(credito));
  valor = d.texto(reais(aberto.saldo));
  data = d.texto(dataBr(DateUtils.dateOnly(DateTime.now())));
  identificador = d.texto();
  focoValor = d.foco();
  registrar('Dar baixa: janela aberta (${reais(aberto.saldo)} em aberto).');
  app.mostrarDialogo(d);
  app.focar(focoValor);
}
