/// Aviso que cobre a tela enquanto a conexão do Modo Cliente cai e volta.
///
/// Abre por cima de tudo (o que estava na tela, inclusive janelas e formulários, continua
/// embaixo), não fecha com Esc e some sozinho quando a sessão é retomada. Esgotado o tempo que
/// o servidor guarda a sessão, a tela de entrada aparece com o motivo.
library;

import 'dart:async';

import 'package:flutter/material.dart';

import '../acesso/canal_servidor.dart' show FaseConexao;
import '../acesso/nucleo_servidor.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart' show rotuloTolerancia;
import 'app.dart';

class AvisoReconexao {
  AvisoReconexao(this.app, this.canal) {
    canal.situacao.addListener(_mudou);
    _mudou();
  }

  final App app;
  final NucleoServidor canal;
  Dialogo? _janela;
  final _queda = Stopwatch();

  void _mudou() {
    final situacao = canal.situacao.value;
    switch (situacao.fase) {
      case FaseConexao.reconectando:
        if (_janela == null) {
          _queda
            ..reset()
            ..start();
          // Chega ao log do servidor quando a conexão voltar (o log do Modo Cliente fica lá).
          unawaited(
            registrar(
              'Conexão com o servidor caiu. Reconectando.',
              nivel: 'warning',
            ),
          );
          _abrir();
        }
        _janela?.atualizar();
      case FaseConexao.conectada:
        final janela = _janela;
        if (janela == null) return;
        _janela = null;
        app.fecharEsta(janela);
        final ms = situacao.decorridoMs > 0
            ? situacao.decorridoMs
            : _queda.elapsedMilliseconds;
        final segundos = (ms / 1000).toStringAsFixed(1);
        final tentativa = situacao.tentativa > 0 ? situacao.tentativa : 1;
        unawaited(
          registrar(
            'Conexão com o servidor restabelecida em $segundos s, na tentativa $tentativa.',
          ),
        );
        app.toast('Conexão com o servidor restabelecida.');
      case FaseConexao.encerrada:
        _fechar();
    }
  }

  void _abrir() {
    final janela = Dialogo(
      marcador: App.marcadorReconexao,
      largura: 480,
      titulo: (_) => textoTitulo('Conexão com o servidor perdida'),
      conteudo: (context) {
        final situacao = canal.situacao.value;
        final limite = situacao.limiteSegundos > 0
            ? rotuloTolerancia(situacao.limiteSegundos)
            : rotuloTolerancia(90);
        return col(
          [
            lin(
              [
                anel(tamanho: 18, traco: 2),
                // O número muda sozinho: a trilha registra só que está tentando.
                ForaDaTrilha(
                  resumo: 'Reconectando ao servidor',
                  child: Tx(
                    situacao.tentativa > 1
                        ? 'Reconectando… tentativa ${situacao.tentativa}.'
                        : 'Reconectando…',
                    idLayout: 'Texto.reconexao.situacao',
                  ),
                ),
              ],
              espaco: 10,
              idLayout: 'Grupo.reconexao.lin.situacao',
            ),
            Tx(
              'O Baiacu tenta sozinho por até $limite. O que está aberto na tela continua aqui, e nenhuma operação é repetida sem conferir com o servidor.',
              tam: Letra.apoio,
              cor: Theme.of(context).colorScheme.onSurfaceVariant,
              idLayout: 'Texto.reconexao.explicacao',
            ),
          ],
          espaco: 12,
          idLayout: 'Grupo.reconexao.col.conteudo',
        );
      },
      acoes: (_) => [
        Botao.texto(
          'Sair',
          icone: Icons.logout,
          idLayout: 'Botao.reconexao.sair',
          aoClicar: () => unawaited(app.sair(forcar: true)),
        ),
        Botao(
          'Tentar agora',
          icone: Icons.refresh,
          idLayout: 'Botao.reconexao.tentarAgora',
          aoClicar: canal.tentarAgora,
        ),
      ],
      idLayout: 'Janela.reconexao',
    );
    _janela = janela;
    app.mostrarDialogo(janela);
  }

  void _fechar() {
    final janela = _janela;
    _janela = null;
    if (janela != null) app.fecharEsta(janela);
  }

  void descartar() {
    canal.situacao.removeListener(_mudou);
    _fechar();
  }
}
