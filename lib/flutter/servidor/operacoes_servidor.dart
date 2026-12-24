import 'package:flutter/material.dart';

import '../kit/flet.dart';

/// Uma ação registrada pelo servidor (entrada de usuário, emissão, cadastro…).
class OperacaoServidor {
  const OperacaoServidor({
    required this.seq,
    required this.quando,
    required this.operador,
    required this.computador,
    required this.prestador,
    required this.acao,
    required this.falhou,
  });

  factory OperacaoServidor.deJson(Map<String, dynamic> dados) =>
      OperacaoServidor(
        seq: dados['seq'] as int,
        quando: DateTime.fromMillisecondsSinceEpoch(
          (dados['quando'] as int) * 1000,
        ),
        operador: dados['operador'] as String? ?? '',
        computador: dados['computador'] as String? ?? '',
        prestador: dados['prestador'] as String? ?? '',
        acao: dados['acao'] as String? ?? '',
        falhou: dados['falhou'] == true,
      );

  final int seq;
  final DateTime quando;
  final String operador;
  final String computador;
  final String prestador;
  final String acao;
  final bool falhou;

  String get horario {
    String d(int n) => n.toString().padLeft(2, '0');
    final q = quando;
    return '${d(q.day)}/${d(q.month)}/${d(q.year % 100)} ${d(q.hour)}:${d(q.minute)}:${d(q.second)}';
  }

  /// Quem fez, em destaque na lista.
  String get autor => operador.isNotEmpty
      ? operador
      : computador.isNotEmpty
      ? 'Computador $computador'
      : 'Computador';

  /// O restante da frase: "em RECEPCAO no prestador ACME LTDA emitiu uma NFS-e". Quando a ação
  /// falha, o servidor já manda o texto certo ("tentou emitir uma NFS-e, sem sucesso").
  String get complemento => [
    if (operador.isNotEmpty && computador.isNotEmpty) 'em $computador',
    if (prestador.isNotEmpty) 'no prestador $prestador',
    acao,
  ].join(' ');

  String get frase => '$autor $complemento';
}

/// Lista das operações, da mais recente para a mais antiga. Só monta as linhas visíveis.
///
/// No topo, acompanha em tempo real: o que chega aparece em cima. Quem rola para baixo para ler
/// fica parado onde está (o que chega entra acima, fora da vista) até voltar ao topo, rolando
/// ou pelo aviso das operações novas.
class ListaOperacoes extends StatefulWidget {
  const ListaOperacoes({
    super.key,
    required this.operacoes,
    required this.ativo,
  });

  /// Da mais recente para a mais antiga. O painel acrescenta as novas no começo desta mesma
  /// lista.
  final List<OperacaoServidor> operacoes;
  final bool ativo;

  @override
  State<ListaOperacoes> createState() => _ListaOperacoesState();
}

class _ListaOperacoesState extends State<ListaOperacoes> {
  final _rolagem = ScrollController();

  /// Fora do topo, a lista mostrada fica parada nesta cópia; o que chega só é contado.
  List<OperacaoServidor>? _parada;

  static double get _alturaLinha =>
      TamanhosPainelServidor.linhaOperacao.altura ?? 26;

  @override
  void initState() {
    super.initState();
    _rolagem.addListener(_aoRolar);
  }

  @override
  void dispose() {
    _rolagem.dispose();
    super.dispose();
  }

  /// Mais de meia linha abaixo do topo, a lista para onde está; de volta ao topo, acompanha de
  /// novo (e mostra o que chegou nesse meio-tempo).
  void _aoRolar() {
    final foraDoTopo = _rolagem.position.pixels > _alturaLinha / 2;
    if (foraDoTopo && _parada == null) {
      setState(() => _parada = List.of(widget.operacoes));
    } else if (!foraDoTopo && _parada != null) {
      setState(() => _parada = null);
    }
  }

  /// Quantas operações chegaram depois que a lista parou.
  int _novas(List<OperacaoServidor> parada) {
    final topo = parada.firstOrNull?.seq;
    if (topo == null) return widget.operacoes.length;
    var novas = 0;
    for (final op in widget.operacoes) {
      if (op.seq <= topo) break;
      novas++;
    }
    return novas;
  }

  @override
  void didUpdateWidget(ListaOperacoes antigo) {
    super.didUpdateWidget(antigo);
    final parada = _parada;
    final topo = parada?.firstOrNull?.seq;
    // A lista recomeçou (o serviço reiniciou): volta ao vivo, no topo.
    if (topo != null &&
        (widget.operacoes.isEmpty || widget.operacoes.first.seq < topo)) {
      _parada = null;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _rolagem.hasClients) _rolagem.jumpTo(0);
      });
    }
  }

  void _voltarAoTopo() {
    if (_rolagem.hasClients) {
      _rolagem.animateTo(
        0,
        duration: const Duration(milliseconds: 250),
        curve: Curves.easeOutCubic,
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final cores = Theme.of(context).colorScheme;
    final parada = _parada;
    final operacoes = parada ?? widget.operacoes;
    final novas = parada == null ? 0 : _novas(parada);
    return ElementoLayoutGenerico(
      idLayout: 'Lista.painel_servidor.operacoes',
      child: Ct(
        cor: cores.surface,
        borda: Border.all(color: cores.outlineVariant),
        raio: BorderRadius.circular(12),
        child: operacoes.isEmpty
            ? Center(
                child: Tx(
                  widget.ativo
                      ? 'As ações feitas nos computadores conectados aparecem aqui assim que acontecem.'
                      : 'As operações aparecem aqui quando o servidor estiver em execução.',
                  cor: cores.onSurfaceVariant,
                  idLayout: 'Texto.painel_servidor.operacoesVazio',
                ),
              )
            : Stack(
                children: [
                  ListView.builder(
                    controller: _rolagem,
                    padding: const EdgeInsets.symmetric(
                      horizontal: 16,
                      vertical: 10,
                    ),
                    itemExtent: _alturaLinha,
                    itemCount: operacoes.length,
                    itemBuilder: (_, i) => _linha(operacoes[i], cores),
                  ),
                  if (novas > 0)
                    Positioned(
                      top: 8,
                      right: 20,
                      child: _avisoNovas(novas, cores),
                    ),
                ],
              ),
      ),
    );
  }

  /// Aviso de que chegaram operações enquanto a lista estava parada; o clique volta ao topo.
  Widget _avisoNovas(int novas, ColorScheme cores) => Ct(
    idLayout: 'Ct.painel_servidor.operacoesNovas',
    padding: const EdgeInsets.fromLTRB(10, 5, 12, 5),
    raio: BorderRadius.circular(16),
    cor: cores.primary,
    sombra: const [
      BoxShadow(color: Color(0x33000000), blurRadius: 6, offset: Offset(0, 2)),
    ],
    dica: 'Voltar ao topo e acompanhar em tempo real',
    aoClicar: _voltarAoTopo,
    child: lin(
      [
        Ico(
          Icons.arrow_upward,
          tamanho: 16,
          cor: cores.onPrimary,
          idLayout: 'Ico.painel_servidor.operacoesNovas',
        ),
        Tx(
          novas == 1 ? '1 operação nova' : '$novas operações novas',
          tam: Letra.apoio,
          cor: cores.onPrimary,
          peso: FontWeight.w600,
          idLayout: 'Texto.painel_servidor.operacoesNovas',
        ),
      ],
      espaco: 6,
      idLayout: 'Grupo.painel_servidor.lin.operacoesNovas',
    ),
  );

  Widget _linha(OperacaoServidor op, ColorScheme cores) {
    return lin(
      [
        Tx(
          op.horario,
          fonte: 'Consolas',
          tam: Letra.codigo,
          cor: cores.onSurfaceVariant,
          largura: TamanhosPainelServidor.horarioOperacao.largura,
          idLayout: 'Texto.painel_servidor.operacao.horario',
        ),
        Expanded(
          child: Tx(
            op.autor,
            peso: FontWeight.w600,
            cor: op.falhou ? cores.error : null,
            linhas: 1,
            corte: TextOverflow.ellipsis,
            dica: '${op.horario}\n${op.frase}',
            trechos: [
              TextSpan(
                text: ' ${op.complemento}',
                style: const TextStyle(fontWeight: FontWeight.normal),
              ),
            ],
            idLayout: 'Texto.painel_servidor.operacao.frase',
          ),
        ),
      ],
      espaco: Medida.espacoEntreCampos,
      idLayout: 'Grupo.painel_servidor.operacao',
    );
  }
}
