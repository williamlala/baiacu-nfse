/// Pagamentos: as contas a receber do prestador, numa tabela. Cada serviço do cadastro de um cliente tem a
/// sua conta de pagamento, mesmo zerada, com um registro por NFS-e (clique na linha). As contas de controle
/// (em laranja) e o crédito de cliente, que não é conta, entram por "Gerenciar clientes". As notas canceladas
/// com pagamento vinculado ficam nas PENDÊNCIAS do cliente, sempre no começo da tabela.
///
/// Por enquanto só no Baiacu para Windows (o Modo Cliente e o navegador não mostram o módulo;
/// o servidor recusa `pagamentos.*`). Tudo vem numa chamada só (`pagamentos.listar`) e os filtros
/// rodam em memória. O filtro Ambiente só separa os lançamentos com nota vinculada, cada um no ambiente
/// em que a nota foi emitida: a conta e o que não tem nota aparecem nos dois.
library;

import 'dart:async';

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';
import '../kit/tabela.dart';

import 'busca_cliente.dart';
import 'conta_pagamento.dart';
import 'pagamentos_ajuda.dart';
import 'pagamentos_da_nota.dart';
import 'pagamentos_dados.dart';
import 'pagamentos_historico.dart';
import 'periodo.dart'
    show
        abrirDataPagamento,
        abrirPeriodo,
        abrirVencimento,
        dataBr,
        dataIso,
        larguraPeriodoComDatas,
        textoDoIntervalo;

part 'pagamentos_clientes.dart';
part 'pagamentos_credito.dart';
part 'pagamentos_janelas.dart';
part 'pagamentos_pendencias.dart';

class TelaPagamentos extends StatefulWidget {
  const TelaPagamentos({super.key, required this.app});
  final App app;

  @override
  State<TelaPagamentos> createState() => PagamentosState();
}

const _situacoes = [
  ('todas', 'Todas'),
  ('abertas', 'Em aberto'),
  ('vencidas', 'Vencidas'),
  ('quitadas', 'Quitadas'),
  ('vazias', 'Zeradas'),
  ('canceladas', 'Canceladas'),
  (tipoCredito, 'Com crédito'),
  ('pendencias', 'Pendências'),
];

const _periodos = [
  ('todos', 'Qualquer vencimento'),
  ('mes', 'Vencem este mês'),
  ('mes_ant', 'Venceram no mês anterior'),
  ('ano', 'Vencem este ano'),
  ('custom', 'Personalizado'),
];

/// As opções do filtro Vencimento. Com um período personalizado em uso, o campo mostra as datas no lugar da
/// palavra ([intervalo]).
List<Opcao> _opcoesDePeriodo([String intervalo = '']) => [
  for (final (codigo, nome) in _periodos)
    codigo == 'custom' && intervalo.isNotEmpty
        ? Opcao(codigo, intervalo, naLista: nome)
        : Opcao(codigo, nome),
];

const _ambientes = [(ambProducao, 'Produção'), (ambHomologacao, 'Homologação')];

/// Uma linha da tabela: a conta e a soma dos lançamentos que passam no filtro de vencimento.
typedef _Linha = ({ContaPagamento conta, ResumoConta resumo});

/// Colunas da tabela. Conta e Cliente dividem o que sobra; em janela estreita o Recebido sai (ele
/// está na janela da conta).
enum _Coluna {
  conta('Conta', 120),
  cliente('Cliente', 130),
  vencimento('Vencimento', 112),
  recebido('Recebido', 104),
  saldo('Em aberto', 104),
  situacao('Situação', 130);

  const _Coluna(this.rotulo, this.largura);
  final String rotulo;
  final double largura;

  /// As colunas que cabem em [disponivel], com a largura do texto de cada uma.
  static Map<_Coluna, double> em(double disponivel) {
    final colunas = {
      for (final c in values)
        if (c != recebido || disponivel >= TamanhosPagamentos.larguraTabelaInteira) c: c.largura,
    };
    // As folgas da tabela (TabelaCabecalhoFixo): 14 por coluna e 17 em cada ponta.
    final sobra = disponivel - colunas.values.fold(2 * 17.0, (a, b) => a + b + 14);
    if (sobra > 0) {
      colunas[conta] = conta.largura + (sobra * .42).floorToDouble();
      colunas[cliente] = cliente.largura + (sobra * .58).floorToDouble();
    }
    return colunas;
  }
}

class PagamentosState extends State<TelaPagamentos> with TelaGuardada<TelaPagamentos> {
  @override
  App get app => widget.app;

  @override
  int get indiceDaTela => App.navPagamentos;

  // ---- dados ---------------------------------------------------------------------------- //
  var _contas = <ContaPagamento>[];
  var _creditos = <String, CreditoDeCliente>{}; // por cliente (chaveDoCliente)
  var _pagamentos = <Map<String, dynamic>>[];
  var _hoje = dataIso(DateTime.now());
  var _carregando = false;
  var _recarregar = false;
  var _carregou = false;
  String? _erro;

  // ---- filtros -------------------------------------------------------------------------- //
  final _busca = TextEditingController();
  final _ddSituacao = Suspensa(valor: 'todas', opcoes: opcoesDe(_situacoes));
  final _ddPeriodo = Suspensa(valor: 'todos', opcoes: _opcoesDePeriodo());
  late final _ddAmbiente = Suspensa(valor: app.ambiente, opcoes: opcoesDe(_ambientes));
  var _ambienteDoPrograma = ''; // o que valia na última vez que se olhou
  String _periodoAnt = 'todos';
  DateTime? _de, _ate;
  Timer? _atraso;
  (_Coluna, bool)? _ordem; // null = o que pede atenção primeiro

  // ---- derivados (recalculados quando os dados ou os filtros mudam) --------------------- //
  var _visiveis = <ContaPagamento>[]; // as contas com os lançamentos do ambiente escolhido
  var _pendencias = <PendenciasDoCliente>[]; // as do ambiente escolhido, de todos os clientes
  var _pendentes = <PendenciasDoCliente>[]; // as que a tabela mostra, antes das contas
  var _linhas = <_Linha>[];
  final _pagamentosDe = <int, List<Map<String, dynamic>>>{}; // por lançamento

  final _buscaDoRegistro = <String, String>{}; // montada na primeira pesquisa da janela da conta
  int _aReceber = 0, _vencido = 0, _recebidoMes = 0;
  int _qtdAbertas = 0, _qtdClientes = 0, _qtdVencidos = 0, _qtdRecebidosMes = 0;

  // ---- a janela da conta ---------------------------------------------------------------- //
  Dialogo? _janelaDaConta;
  int _contaDaJanela = 0;
  TextEditingController? _buscaDaJanela;
  var _registrosDaJanela = const <RegistroConta>[]; // em ordem e já com a pesquisa
  final _expandidos = <String>{}; // a chave de cada registro aberto

  // ---- Gerenciar clientes --------------------------------------------------------------- //
  Dialogo? _janelaDosClientes;
  VoidCallback? _refazerCliente; // o que a janela mostra do cliente escolhido
  VoidCallback? _refazerCredito; // o que a janela Gerenciar crédito mostra

  // ---- as pendências e a exclusão em lote ------------------------------------------------ //
  Dialogo? _janelaDasPendencias, _janelaDoLote;
  String _pendenciasDaJanela = '';

  @override
  void initState() {
    super.initState();
    _ambienteDoPrograma = _ddAmbiente.valor!;
    app.aoEntrar[App.navPagamentos] = _entrar;
    app.aoTrocarPrestador.add(_trocouPrestador);
    app.aoMudarNotas.add(_notasMudaram);
    app.aoMudarPagamentos.add(_notasMudaram);
  }

  @override
  void dispose() {
    app.aoEntrar.remove(App.navPagamentos);
    app.aoTrocarPrestador.remove(_trocouPrestador);
    app.aoMudarNotas.remove(_notasMudaram);
    app.aoMudarPagamentos.remove(_notasMudaram);
    _atraso?.cancel();
    _busca.dispose();
    super.dispose();
  }

  void _entrar() {
    _acompanharAmbiente();
    unawaited(_carregar());
  }

  /// O filtro abre no ambiente do programa e o segue quando ele muda; fora isso, fica como a pessoa
  /// deixou.
  void _acompanharAmbiente() {
    if (app.ambiente == _ambienteDoPrograma) return;
    _ambienteDoPrograma = app.ambiente;
    _ddAmbiente.por(app.ambiente);
    _ddAmbiente.avisar();
    _filtrarAmbiente();
  }

  void _trocouPrestador() {
    _acompanharAmbiente();
    _contas = [];
    _creditos = {};
    _pagamentos = [];
    _carregou = false;
    _filtrarAmbiente();
    if (app.navAtual == App.navPagamentos) unawaited(_carregar());
  }

  // Uma nota emitida com pagamento vinculado muda as contas, e outro computador também. Fora da tela não
  // faz nada: entrar nela já recarrega.
  void _notasMudaram() {
    if (app.navAtual == App.navPagamentos) unawaited(_carregar());
  }

  Future<void> _carregar() async {
    final prest = app.prestador;
    if (prest.isEmpty || !app.temPermissao('pagamentos')) return;
    if (_carregando) {
      _recarregar = true; // algo mudou no meio da leitura: lê de novo no fim
      return;
    }
    setState(() => _carregando = true);
    do {
      _recarregar = false;
      await app.emSegundoPlano(() async {
        final atual = app.prestador;
        try {
          final r = await chamar<Map>('pagamentos.listar', {'prestador': atual});
          if (!mounted || atual != app.prestador) return;
          final lido = lerPagamentos(r);
          _contas = lido.contas;
          _creditos = lido.creditos;
          _pagamentos = [
            for (final p in (r['pagamentos'] as List? ?? const []))
              Map<String, dynamic>.from(p as Map),
          ];
          _hoje = (r['hoje'] as String?) ?? dataIso(DateTime.now());
          _erro = null;
          _carregou = true;
        } catch (e) {
          _erro = 'Não foi possível carregar os pagamentos: $e';
          registrar(_erro!, nivel: 'error');
        }
      });
      if (!mounted) return;
    } while (_recarregar);
    _carregando = false;
    _filtrarAmbiente();
  }

  int _int(Object? v) => (v as num?)?.toInt() ?? 0;

  /// O ambiente que a tela está mostrando.
  String get _ambiente => _ddAmbiente.valor ?? app.ambiente;

  /// O crédito que um cliente tem para usar em [ambiente] (sem dizer, no que a tela mostra).
  int _creditoDe(String documento, String cliente, [String? ambiente]) =>
      _creditos[chaveDoCliente(documento, cliente)]?.disponivelEm(ambiente ?? _ambiente) ?? 0;

  /// As contas com os lançamentos do ambiente escolhido, e o resto dos filtros.
  void _filtrarAmbiente() {
    _visiveis = [for (final c in _contas) c.noAmbiente(_ambiente)];
    _pendencias = PendenciasDoCliente.das(_visiveis)
      ..sort((a, b) => semAcento(a.cliente).compareTo(semAcento(b.cliente)));
    _derivar();
  }

  bool _situacaoBate(ContaPagamento c, ResumoConta r) => switch (_ddSituacao.valor) {
    'abertas' => r.saldo > 0,
    'vencidas' => r.vencido > 0,
    'quitadas' => r.situacao == 'quitada',
    'vazias' => r.situacao == 'vazia',
    'canceladas' => r.situacao == 'cancelada',
    tipoCredito => _creditoDe(c.tomador, c.cliente) > 0, // as contas de quem tem crédito
    'pendencias' => false, // as PENDÊNCIAS não são contas
    _ => true,
  };

  /// Recalcula a tabela e os totais (nunca no build).
  void _derivar() {
    _pagamentosDe.clear();
    _buscaDoRegistro.clear();
    for (final p in _pagamentos) {
      (_pagamentosDe[_int(p['mes'])] ??= []).add(p);
    }
    _somar();

    final (de, ate) = intervalo(_ddPeriodo.valor ?? 'todos', de: _de, ate: _ate);
    final inicio = de == null ? '' : dataIso(de);
    final fim = ate == null ? '9999' : dataIso(ate);
    final semPeriodo = de == null && ate == null;
    final termos = termosBusca(_busca.text);
    final consulta = termos.join();
    // As PENDÊNCIAS vêm sempre antes das contas, em qualquer ordem e vencimento: só a pesquisa e a
    // situação as tiram da frente.
    _pendentes = [
      if (const {'todas', 'pendencias'}.contains(_ddSituacao.valor))
        for (final p in _pendencias)
          if (termos.isEmpty || p.busca.casa(consulta, termos)) p,
    ];
    final linhas = <_Linha>[];
    for (final c in _visiveis) {
      if (termos.isNotEmpty && !c.busca.casa(consulta, termos)) continue;
      var resumo = c.resumo;
      if (!semPeriodo) {
        final noPeriodo = [
          for (final m in c.lancamentos)
            if (m.vencimento.compareTo(inicio) >= 0 && m.vencimento.compareTo(fim) <= 0) m,
        ];
        if (noPeriodo.isEmpty) continue;
        resumo = ResumoConta(noPeriodo);
      }
      if (_situacaoBate(c, resumo)) linhas.add((conta: c, resumo: resumo));
    }
    _linhas = linhas..sort(_comparar);
    if (mounted) setState(() {});
    _atualizarJanelas();
  }

  /// Os quatro totais, do ambiente escolhido.
  void _somar() {
    final hoje = _hoje.substring(0, 7);
    _aReceber = _vencido = _recebidoMes = 0;
    _qtdAbertas = _qtdVencidos = _qtdRecebidosMes = 0;
    final clientes = <String>{};
    for (final c in _visiveis) {
      final r = c.resumo;
      if (r.saldo > 0) {
        _aReceber += r.saldo;
        _qtdAbertas++;
        clientes.add(chaveDoCliente(c.tomador, c.cliente));
      }
      _vencido += r.vencido;
      _qtdVencidos += r.vencidos;
      for (final m in c.lancamentos) {
        for (final p in _pagamentosDe[m.id] ?? const <Map<String, dynamic>>[]) {
          // O que foi pago com o crédito do cliente já contou no dia em que o crédito entrou (abaixo).
          if (p['estornado'] == true || _int(p['credito']) != 0) continue;
          if (!(p['data'] as String).startsWith(hoje)) continue;
          _recebidoMes += _int(p['valor']);
          _qtdRecebidosMes++;
        }
      }
    }
    for (final c in _creditos.values) {
      for (final (:data, :valor, :ambiente, :correcao) in c.recebimentos) {
        if (!data.startsWith(hoje) || (ambiente.isNotEmpty && ambiente != _ambiente)) continue;
        _recebidoMes += valor;
        if (!correcao) _qtdRecebidosMes++;
      }
    }
    _qtdClientes = clientes.length;
  }

  int _comparar(_Linha a, _Linha b) {
    int nomes() {
      final c = semAcento(a.conta.cliente).compareTo(semAcento(b.conta.cliente));
      return c != 0 ? c : semAcento(a.conta.nome).compareTo(semAcento(b.conta.nome));
    }

    final ordem = _ordem;
    if (ordem == null) {
      final s = a.resumo.ordem.compareTo(b.resumo.ordem);
      if (s != 0) return s;
      final v = a.resumo.vencimento.compareTo(b.resumo.vencimento);
      return v != 0 ? v : nomes();
    }
    final (coluna, crescente) = ordem;
    final r = switch (coluna) {
      _Coluna.conta => semAcento(a.conta.nome).compareTo(semAcento(b.conta.nome)),
      _Coluna.cliente => nomes(),
      _Coluna.vencimento => a.resumo.vencimento.compareTo(b.resumo.vencimento),
      _Coluna.recebido => a.resumo.recebido.compareTo(b.resumo.recebido),
      _Coluna.saldo => a.resumo.saldo.compareTo(b.resumo.saldo),
      _Coluna.situacao => a.resumo.ordem.compareTo(b.resumo.ordem),
    };
    return r == 0 ? nomes() : (crescente ? r : -r);
  }

  void _aoBuscar(String _) {
    _atraso?.cancel();
    _atraso = Timer(const Duration(milliseconds: 120), _derivar);
  }

  void _aoPeriodo(String? v) {
    if (v == 'custom') {
      abrirPeriodo(
        app,
        _de,
        _ate,
        (de, ate) {
          _de = de;
          _ate = ate;
          _periodoAnt = 'custom';
          _mostrarPeriodo();
          _derivar();
        },
        () {
          if (_periodoAnt != 'custom') {
            _ddPeriodo.por(_periodoAnt);
            _ddPeriodo.avisar();
          }
        },
      );
      return;
    }
    _periodoAnt = v ?? 'todos';
    _mostrarPeriodo();
    _derivar();
  }

  /// As datas do período personalizado em uso (em branco nos outros).
  String get _intervalo => _periodoAnt == 'custom' ? textoDoIntervalo(_de, _ate) : '';

  /// O campo Vencimento diz o período em uso, haja contas nele ou não.
  void _mostrarPeriodo() {
    _ddPeriodo.opcoes = _opcoesDePeriodo(_intervalo);
    _ddPeriodo.por(_periodoAnt);
    _ddPeriodo.avisar();
  }

  // ---- ações ---------------------------------------------------------------------------- //

  /// [varios] dá o aviso quando a ação pegou mais de um lançamento.
  Future<bool> _executar(
    String metodo,
    Map<String, Object?> args,
    String sucesso, {
    String Function(List<Object?> ids)? varios,
  }) async {
    try {
      final r = await chamar<Object?>(metodo, {'prestador': app.prestador, ...args});
      final ids = r is Map && r['ids'] is List ? r['ids'] as List : const <Object?>[];
      app.toast(ids.length > 1 && varios != null ? varios(ids) : sucesso);
      await _carregar();
      return true;
    } on ErroNucleo catch (e) {
      app.toast(e.msg, erro: true);
      // Recusado porque outra pessoa mudou antes: atrás da janela, a tela mostra como está agora.
      unawaited(_carregar());
    } catch (e) {
      app.toast('$e', erro: true);
    }
    return false;
  }

  void _lancar(ContaPagamento c) =>
      app.exigirPermissao('pagamentos.lancar', () => _abrirLancamento(c));

  /// O que o registro tem de recebido e de agendado, em abas: mexe nos dois, daí as duas permissões.
  void _gerenciarPagamentos(ContaPagamento c, RegistroConta r) => app.exigirPermissao(
    'pagamentos.lancar',
    () => app.exigirPermissao('pagamentos.receber', () => _abrirPagamentosDoRegistro(c, r)),
  );

  void _editarNome(ContaPagamento c, RegistroConta r) =>
      app.exigirPermissao('pagamentos.lancar', () => _abrirNomeDoLancamento(c, r));

  void _novaConta(ClienteDePagamentos cliente) => app.exigirPermissao(
    'pagamentos.lancar',
    () => abrirContaDePagamento(
      app,
      documento: cliente.documento,
      cliente: cliente.nome,
      aoSalvar: () => unawaited(_carregar()),
    ),
  );

  void _editarNomeDaConta(ContaPagamento c) => app.exigirPermissao(
    'pagamentos.lancar',
    () => abrirContaDePagamento(
      app,
      documento: c.tomador,
      cliente: c.cliente,
      conta: c,
      aoSalvar: () => unawaited(_carregar()),
    ),
  );

  /// Cancela [partes] (as parcelas de uma nota ou o lançamento). [nome]: como a mensagem se
  /// refere a elas.
  void _cancelar(String nome, List<LancamentoConta> partes) => app.exigirPermissao(
    'pagamentos.excluir',
    () => _perguntar(
      titulo: 'Cancelar lançamento',
      icone: Icons.block,
      texto:
          'Sai do que há a receber: $nome. Os pagamentos já registrados continuam no histórico.'
          '${partes.first.temNota ? ' A nota não muda.' : ''}',
      botao: 'Cancelar lançamento',
      aoOk: (motivo) => _executar('pagamentos.cancelar_conta', {
        'meses': [for (final m in partes) m.id],
        'motivo': motivo,
      }, 'Lançamento cancelado.'),
    ),
  );

  /// " (1 com nota de homologação, fora do filtro)": o que a ação na conta inteira também pega e a tela
  /// não está mostrando.
  String _foraDoFiltro(int todos, int vistos) => todos == vistos
      ? ''
      : ' (${todos - vistos} com nota de '
            '${_ambiente == ambProducao ? 'homologação' : 'produção'}, fora do filtro)';

  /// "3 lançamentos cancelados": o que o núcleo mudou vem por parcela, e a tela conta como a tabela, em que
  /// as parcelas de um lançamento são uma linha só.
  String _quantosDaConta(ContaPagamento c, List<Object?> ids, String um, String varios) {
    final n = c.inteira.registros.where((r) => r.partes.any((m) => ids.contains(m.id))).length;
    return n == 1 ? '1 lançamento $um' : '$n lançamentos $varios';
  }

  int _emAberto(ContaPagamento c) => c.registros.where((r) => r.resumo.abertos > 0).length;

  void _desativarConta(ContaPagamento c) => app.exigirPermissao(
    'pagamentos.excluir',
    () => _perguntar(
      titulo: 'Desativar conta',
      icone: Icons.block,
      texto:
          'Cancela ${switch (_emAberto(c.inteira)) {
            1 => 'o lançamento em aberto',
            final n => 'os $n lançamentos em aberto',
          }}'
          '${_foraDoFiltro(_emAberto(c.inteira), _emAberto(c))} de "${c.nome}", de '
          '${c.cliente}. O que já foi recebido continua como está.',
      botao: 'Desativar conta',
      aoOk: (motivo) => _executar(
        'pagamentos.cancelar_conta',
        {'conta': c.id, 'motivo': motivo},
        'Conta desativada.',
        varios: (ids) => 'Conta desativada: ${_quantosDaConta(c, ids, 'cancelado', 'cancelados')}.',
      ),
    ),
  );

  void _reabrir(List<LancamentoConta> partes) => app.exigirPermissao(
    'pagamentos.excluir',
    () => _executar(
      'pagamentos.reabrir_conta',
      {
        'meses': [for (final m in partes) m.id],
      },
      'Lançamento reaberto.',
    ),
  );

  void _reativarConta(ContaPagamento c) => app.exigirPermissao(
    'pagamentos.excluir',
    () => _executar(
      'pagamentos.reabrir_conta',
      {'conta': c.id},
      'Conta reativada.',
      varios: (ids) => 'Conta reativada: ${_quantosDaConta(c, ids, 'reaberto', 'reabertos')}.',
    ),
  );

  void _excluir(String nome, List<LancamentoConta> partes) =>
      app.exigirPermissao('pagamentos.excluir', () => _confirmarExclusaoDe(nome, partes));

  void _editarVarios(ContaPagamento c) =>
      app.exigirPermissao('pagamentos.excluir', () => _abrirLote(c));

  void _excluirConta(ContaPagamento c) =>
      app.exigirPermissao('pagamentos.excluir', () => _confirmarExclusaoDaConta(c));

  void _estornar(Map<String, dynamic> p) => app.exigirPermissao(
    'pagamentos.receber',
    () => _perguntar(
      titulo: 'Estornar pagamento',
      icone: Icons.undo,
      texto:
          'O valor de ${reais(_int(p['valor']))} volta para '
          '${_int(p['credito']) == 0 ? '' : 'o crédito de cliente e para '}o saldo do lançamento. O '
          'pagamento fica no histórico, marcado como estornado.',
      botao: 'Estornar',
      aoOk: (motivo) => _executar('pagamentos.estornar_pagamento', {
        'id': p['id'],
        'motivo': motivo,
      }, 'Pagamento estornado.'),
    ),
  );

  // ---- desenho -------------------------------------------------------------------------- //

  PopupMenuItem<String> _item(IconData icone, String rotulo, VoidCallback aoClicar) =>
      PopupMenuItem<String>(
        value: rotulo,
        height: 44,
        mouseCursor: SystemMouseCursors.click,
        onTap: aoClicar,
        child: lin(
          [
            Ico(icone, tamanho: 18, idLayout: 'Pagamentos.menu.icone:$rotulo'),
            // O menu tem largura máxima: com a letra ampliada, o item longo quebra a linha.
            Flexible(child: Tx(rotulo, linhas: 2, idLayout: 'Pagamentos.menu:$rotulo')),
          ],
          justa: true,
          idLayout: 'Grupo.pagamentos.menu',
        ),
      );

  /// O "Gerenciar conta" da janela dela.
  List<PopupMenuEntry<String>> _acoesDaConta(ContaPagamento c) => [
    _item(Icones.editar, 'Editar nome', () => _editarNomeDaConta(c)),
    if (c.lancamentos.isNotEmpty)
      _item(Icons.checklist, 'Editar lançamentos', () => _editarVarios(c)),
    // Daqui para baixo vale para a conta inteira, com o que o filtro Ambiente deixou de fora.
    if (c.inteira.resumo.abertos > 0)
      _item(Icons.block, 'Desativar conta', () => _desativarConta(c)),
    if (c.inteira.resumo.situacao == 'cancelada')
      _item(Icons.settings_backup_restore, 'Reativar conta', () => _reativarConta(c)),
    // A conta do serviço existe enquanto ele estiver no cadastro do cliente.
    if (c.servico.isEmpty &&
        c.inteira.lancamentos.every((m) => m.recebido == 0) &&
        c.inteira.pendentes.isEmpty)
      _item(Icones.excluir, 'Excluir conta', () => _excluirConta(c)),
  ];

  Widget _indicador(
    String id,
    String titulo,
    String valor,
    IconData icone,
    Color cor,
    String rodape,
  ) {
    final cores = Theme.of(context).colorScheme;
    return Expanded(
      child: Ct(
        cor: cores.surface,
        raio: BorderRadius.circular(14),
        borda: Border.all(color: cores.outlineVariant),
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
        child: col(
          [
            lin(
              [
                Ct(
                  largura: 30,
                  altura: 30,
                  alinhar: Alignment.center,
                  cor: cor.withValues(alpha: .13),
                  raio: BorderRadius.circular(8),
                  child: Ico(icone, cor: cor, tamanho: 17, idLayout: 'Pagamentos.$id.icone'),
                ),
                Expanded(
                  child: Tx(
                    titulo,
                    peso: FontWeight.w600,
                    linhas: 1,
                    corte: TextOverflow.ellipsis,
                    dica: titulo,
                    idLayout: 'Pagamentos.$id.rotulo',
                  ),
                ),
              ],
              espaco: 8,
              idLayout: 'Grupo.pagamentos.$id.topo',
            ),
            FittedBox(
              fit: BoxFit.scaleDown,
              alignment: Alignment.centerLeft,
              child: Tx(valor, tam: 22, peso: FontWeight.w700, idLayout: 'Pagamentos.$id.valor'),
            ),
            Tx(
              rodape,
              tam: Letra.apoio,
              cor: cores.onSurfaceVariant,
              linhas: 1,
              corte: TextOverflow.ellipsis,
              dica: rodape,
              idLayout: 'Pagamentos.$id.rodape',
            ),
          ],
          espaco: 6,
          idLayout: 'Grupo.pagamentos.$id',
        ),
      ),
    );
  }

  Widget _selo(String situacao, String texto) {
    final cores = Theme.of(context).colorScheme;
    final cor = switch (situacao) {
      'vencida' => cores.error,
      'quitada' => Colors.green.shade700,
      'cancelada' || 'vazia' => cores.onSurfaceVariant,
      'pendencia' => corAviso,
      _ => cores.primary,
    };
    return Ct(
      cor: cor.withValues(alpha: .12),
      raio: BorderRadius.circular(20),
      padding: const EdgeInsets.fromLTRB(10, 3, 10, 3),
      child: Tx(
        texto,
        tam: Letra.apoio,
        peso: FontWeight.w600,
        cor: cor,
        linhas: 1,
        idLayout: 'Pagamentos.selo',
      ),
    );
  }

  /// Uma linha da tabela, com o conteúdo de cada coluna: um texto (com cor e peso) ou o selo.
  DataRow _linhaDaTabela(
    Map<_Coluna, double> colunas,
    LocalKey chave, {
    required (String, Color?, FontWeight?) Function(_Coluna coluna) texto,
    required Widget selo,
    required String trilha,
    required VoidCallback aoAbrir,
  }) => DataRow(
    key: chave,
    color: hoverPadrao,
    mouseCursor: WidgetStateMouseCursor.clickable,
    onSelectChanged: (_) {
      Trilha.acao(context, trilha);
      aoAbrir();
    },
    cells: [
      for (final MapEntry(key: coluna, value: largura) in colunas.entries)
        DataCell(
          Ct(
            largura: largura,
            alinhar: switch (coluna) {
              _Coluna.conta || _Coluna.cliente => Alignment.centerLeft,
              _Coluna.recebido || _Coluna.saldo => Alignment.centerRight,
              _ => Alignment.center,
            },
            child: coluna == _Coluna.situacao
                ? selo
                : switch (texto(coluna)) {
                    (final valor, final cor, final peso) => TxCorte(
                      valor,
                      largura: largura,
                      solto: true,
                      cor: cor,
                      peso: peso,
                    ),
                  },
          ),
        ),
    ],
  );

  /// O nome da conta de controle é laranja em todo lugar, para não se confundir com as de serviço.
  Color? _corDaConta(ContaPagamento c) => c.deServico ? null : corAviso;

  DataRow _linha(_Linha l, Map<_Coluna, double> colunas, LocalKey chave) {
    final cores = Theme.of(context).colorScheme;
    final (conta: c, resumo: r) = l;
    final apagada = r.situacao == 'cancelada' ? cores.onSurfaceVariant : null;
    return _linhaDaTabela(
      colunas,
      chave,
      texto: (coluna) => switch (coluna) {
        _Coluna.conta => (c.nome, apagada ?? _corDaConta(c), FontWeight.w600),
        _Coluna.cliente => (c.cliente, apagada, null),
        _Coluna.vencimento => (
          r.vencimento.isEmpty ? '—' : dataIsoParaBr(r.vencimento),
          r.situacao == 'vencida' ? cores.error : apagada,
          null,
        ),
        _Coluna.recebido => (reais(r.recebido), apagada, null),
        _ => (reais(r.saldo), apagada, r.saldo > 0 ? FontWeight.w600 : null),
      },
      selo: _selo(r.situacao, r.rotulo),
      trilha: 'abriu a conta "${c.nome}"',
      aoAbrir: () => _abrirConta(c),
    );
  }

  /// PENDÊNCIAS de um cliente: o que estava vinculado a notas canceladas.
  DataRow _linhaDasPendencias(
    PendenciasDoCliente p,
    Map<_Coluna, double> colunas,
    LocalKey chave,
  ) => _linhaDaTabela(
    colunas,
    chave,
    texto: (coluna) => switch (coluna) {
      _Coluna.conta => (PendenciasDoCliente.nome, corAviso, FontWeight.w600),
      _Coluna.cliente => (p.cliente, null, null),
      _Coluna.recebido => (reais(p.recebido), null, null),
      _ => ('—', null, null),
    },
    selo: _selo('pendencia', p.rotulo),
    trilha: 'abriu as PENDÊNCIAS de "${p.cliente}"',
    aoAbrir: () => _abrirPendencias(p),
  );

  Widget _tabela(bool inerte) => LayoutBuilder(
    builder: (context, limites) {
      final colunas = _Coluna.em(limites.maxWidth);
      final ordem = _ordem;
      DataColumn cabecalho(_Coluna coluna) => DataColumn(
        label: Tx(
          coluna.rotulo,
          tam: 13,
          peso: FontWeight.bold,
          linhas: 1,
          semQuebra: true,
          idLayout: 'Pagamentos.tabela.coluna:${coluna.rotulo}',
        ),
        headingRowAlignment: MainAxisAlignment.center,
        mouseCursor: inerte
            ? const WidgetStatePropertyAll(SystemMouseCursors.basic)
            : WidgetStateMouseCursor.clickable,
        onSort: inerte
            ? null
            : (_, crescente) {
                _ordem = (coluna, crescente);
                _derivar();
              },
      );
      return TabelaCabecalhoFixo(
        larguras: [...colunas.values],
        quantidade: _pendentes.length + _linhas.length,
        alturaLinha: Medida.linhaDaTabela,
        alturaCabecalho: Medida.cabecalhoDaTabela,
        entradas: [
          _linhas,
          _pendentes,
          inerte,
          _ordem,
          limites.maxWidth,
          Theme.of(context).colorScheme,
        ],
        montar: (primeira, ultima, chave) => TabelaPadrao(
          headingRowHeight: Medida.cabecalhoDaTabela,
          dataRowMinHeight: Medida.linhaDaTabela,
          dataRowMaxHeight: Medida.linhaDaTabela,
          columnSpacing: 14,
          sortColumnIndex: ordem == null || !colunas.containsKey(ordem.$1)
              ? null
              : colunas.keys.toList().indexOf(ordem.$1),
          sortAscending: ordem?.$2 ?? true,
          columns: [for (final c in colunas.keys) cabecalho(c)],
          rows: [
            for (var i = primeira; i <= ultima; i++)
              if (i < _pendentes.length)
                _linhaDasPendencias(_pendentes[i], colunas, chave(i))
              else
                _linha(_linhas[i - _pendentes.length], colunas, chave(i)),
          ],
        ),
      );
    },
  );

  Widget _vazio() {
    final cores = Theme.of(context).colorScheme;
    return Center(
      child: col(
        [
          Ico(
            Icons.payments_outlined,
            tamanho: 44,
            cor: cores.primary,
            idLayout: 'Pagamentos.vazio.icone',
          ),
          Tx(
            'Nenhuma conta a receber ainda',
            tam: Letra.subtitulo,
            peso: FontWeight.bold,
            idLayout: 'Pagamentos.vazio.titulo',
          ),
          Tx(
            'Cada serviço cadastrado para um cliente ganha a sua conta aqui, sozinho, e as notas dele entram '
            'nela. Para controlar o que não tem nota, crie uma conta em "Gerenciar clientes".',
            cor: cores.onSurfaceVariant,
            alinhar: TextAlign.center,
            largura: 460,
            idLayout: 'Pagamentos.vazio.texto',
          ),
        ],
        cruzado: CrossAxisAlignment.center,
        justa: true,
        idLayout: 'Grupo.pagamentos.vazio',
      ),
    );
  }

  Widget _cabecalho(bool inerte) => LayoutBuilder(
    // Em janela estreita o "Como funciona" fica só com o ícone (e a dica).
    builder: (context, limites) => lin(
      [
        Expanded(
          child: lin(
            [
              Flexible(
                child: Tx(
                  'Pagamentos',
                  tam: Letra.titulo,
                  peso: FontWeight.bold,
                  linhas: 1,
                  idLayout: 'Pagamentos.titulo',
                ),
              ),
              if (limites.maxWidth >= 900)
                Botao.texto(
                  'Como funciona',
                  icone: Icones.ajuda,
                  aoClicar: () => abrirComoFuncionaPagamentos(app),
                  idLayout: 'Pagamentos.botaoComoFunciona',
                )
              else
                BotaoIcone(
                  Icones.ajuda,
                  dica: 'Como funciona',
                  aoClicar: () => abrirComoFuncionaPagamentos(app),
                  idLayout: 'Pagamentos.botaoComoFuncionaIcone',
                ),
              if (_carregando)
                const SizedBox(
                  width: 16,
                  height: 16,
                  child: CircularProgressIndicator(strokeWidth: 2),
                ),
            ],
            idLayout: 'Grupo.pagamentos.tituloEAjuda',
          ),
        ),
        Botao(
          'Gerenciar clientes',
          icone: Icons.manage_accounts_outlined,
          desabilitado: inerte || !_carregou,
          aoClicar: _abrirClientes,
          idLayout: 'Pagamentos.botaoGerenciarClientes',
        ),
      ],
      idLayout: 'Grupo.pagamentos.cabecalho',
    ),
  );

  Widget _indicadores() {
    final cores = Theme.of(context).colorScheme;
    return lin(
      [
        _indicador(
          'aReceber',
          'A receber',
          reais(_aReceber),
          Icons.account_balance_wallet_outlined,
          cores.primary,
          '$_qtdClientes ${_qtdClientes == 1 ? 'cliente' : 'clientes'}',
        ),
        _indicador(
          'vencido',
          'Vencido',
          reais(_vencido),
          Icons.warning_amber_rounded,
          cores.error,
          _qtdVencidos == 0
              ? 'Nada vencido'
              : '$_qtdVencidos ${_qtdVencidos == 1 ? 'vencimento' : 'vencimentos'}',
        ),
        _indicador(
          'recebido',
          'Recebido no mês',
          reais(_recebidoMes),
          Icons.trending_up,
          Colors.green.shade700,
          '$_qtdRecebidosMes ${_qtdRecebidosMes == 1 ? 'pagamento' : 'pagamentos'}',
        ),
        _indicador(
          'abertas',
          'Contas em aberto',
          '$_qtdAbertas',
          Icons.receipt_long_outlined,
          corAviso,
          'Com valor a receber',
        ),
      ],
      idLayout: 'Grupo.pagamentos.indicadores',
    );
  }

  Widget _filtros() => lin(
    [
      // A pesquisa cede largura para os filtros ficarem na mesma linha em janela estreita.
      Flexible(
        child: ConstrainedBox(
          constraints: BoxConstraints(maxWidth: TamanhosPagamentos.busca.largura!),
          child: CampoTexto(
            controle: _busca,
            rotulo: 'Pesquisar cliente, conta ou nota',
            iconePrefixo: const Icon(Icons.search),
            aoMudar: _aoBuscar,
            idLayout: TamanhosPagamentos.busca.id,
          ),
        ),
      ),
      ListaSuspensa(
        estado: _ddSituacao,
        rotulo: 'Situação',
        largura: TamanhosPagamentos.situacao.largura!,
        buscar: false,
        aoSelecionar: (_) => _derivar(),
        idLayout: TamanhosPagamentos.situacao.id,
      ),
      ListaSuspensa(
        estado: _ddPeriodo,
        rotulo: 'Vencimento',
        largura: _intervalo.isEmpty ? TamanhosPagamentos.periodo.largura! : larguraPeriodoComDatas,
        buscar: false,
        aoSelecionar: _aoPeriodo,
        idLayout: TamanhosPagamentos.periodo.id,
      ),
      ListaSuspensa(
        estado: _ddAmbiente,
        rotulo: 'Ambiente',
        largura: TamanhosPagamentos.ambiente.largura!,
        buscar: false,
        aoSelecionar: (_) => _filtrarAmbiente(),
        idLayout: TamanhosPagamentos.ambiente.id,
      ),
    ],
    idLayout: 'Grupo.pagamentos.filtros',
  );

  @override
  Widget build(BuildContext context) {
    final cores = Theme.of(context).colorScheme;
    final inerte = travado(context);
    final Widget corpo;
    if (_erro != null && _contas.isEmpty) {
      corpo = Center(
        child: col(
          [
            Tx(_erro!, cor: cores.error, idLayout: 'Pagamentos.erro'),
            Botao.contorno(
              'Tentar de novo',
              icone: Icons.refresh,
              aoClicar: () => unawaited(_carregar()),
              idLayout: 'Pagamentos.tentarDeNovo',
            ),
          ],
          cruzado: CrossAxisAlignment.center,
          justa: true,
          idLayout: 'Grupo.pagamentos.erro',
        ),
      );
    } else if (!_carregou) {
      corpo = const SizedBox.shrink();
    } else if (_contas.isEmpty) {
      corpo = _vazio();
    } else if (_linhas.isEmpty && _pendentes.isEmpty) {
      corpo = Center(
        child: Tx(
          'Nenhuma conta com estes filtros.',
          cor: cores.onSurfaceVariant,
          idLayout: 'Pagamentos.semFiltro',
        ),
      );
    } else {
      corpo = _tabela(inerte);
    }
    return col(
      [_cabecalho(inerte), _indicadores(), _filtros(), Expanded(child: corpo)],
      espaco: 14,
      idLayout: 'Grupo.pagamentos.tela',
    );
  }
}
