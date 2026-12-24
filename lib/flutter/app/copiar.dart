/// O botão de copiar ao lado de um dado (chave de acesso, e-mail do suporte).
library;

import 'package:flutter/material.dart';

import '../kit/flet.dart';
import 'app.dart';
import 'sistema.dart';

/// Copia [texto]: o ícone de papel vira um certinho depois de copiar e volta sozinho
/// ([tempoCopiado]). O relógio é do próprio botão e sai junto com a janela.
class BotaoCopiar extends StatefulWidget {
  const BotaoCopiar({
    super.key,
    required this.app,
    required this.texto,
    required this.oQue,
    required this.copiado,
    required this.idLayout,
    this.permissao,
    this.tamanho = 16,
    this.largura,
    this.altura,
    this.estilo,
  });

  final App app;
  final String texto;

  /// "Copiar chave de acesso" e "Chave de acesso copiada": a dica antes e depois.
  final String oQue, copiado;
  final String idLayout;

  /// A permissão exigida para copiar, se houver.
  final String? permissao;

  /// Tamanho do ícone: perto do tamanho da letra ao lado.
  final double tamanho;
  final double? largura, altura;
  final ButtonStyle? estilo;

  @override
  State<BotaoCopiar> createState() => _BotaoCopiarState();
}

class _BotaoCopiarState extends State<BotaoCopiar> {
  final _copiado = MarcaCopiado();

  @override
  void dispose() {
    _copiado.dispose();
    super.dispose();
  }

  void _copiar() => copiar(
    widget.app,
    widget.texto,
    aviso: '${widget.copiado}.',
    aoCopiar: () {
      if (mounted) _copiado.marcar();
    },
  );

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<bool>(
    valueListenable: _copiado,
    builder: (_, copiado, _) => BotaoIcone(
      copiado ? Icons.check : Icons.content_copy,
      tamanho: widget.tamanho,
      dica: copiado ? widget.copiado : widget.oQue,
      aoClicar: switch (widget.permissao) {
        null => _copiar,
        final chave => () => widget.app.exigirPermissao(chave, _copiar),
      },
      largura: widget.largura,
      altura: widget.altura,
      estilo: widget.estilo,
      idLayout: widget.idLayout,
    ),
  );
}

/// Botão de copiar colado num texto corrido: cabe na altura da linha, com o halo centrado.
const estiloCopiarNoTexto = ButtonStyle(
  fixedSize: WidgetStatePropertyAll<Size?>(Size.square(24)),
  minimumSize: WidgetStatePropertyAll<Size?>(Size.zero),
  padding: WidgetStatePropertyAll<EdgeInsetsGeometry?>(EdgeInsets.zero),
  iconSize: WidgetStatePropertyAll<double?>(14),
  shape: WidgetStatePropertyAll<OutlinedBorder?>(CircleBorder()),
  alignment: Alignment.center,
  tapTargetSize: MaterialTapTargetSize.shrinkWrap,
  visualDensity: VisualDensity.standard,
);
