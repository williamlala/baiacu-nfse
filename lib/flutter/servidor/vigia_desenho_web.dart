import 'dart:async';
import 'dart:js_interop';

import 'package:flutter/scheduler.dart';
import 'package:web/web.dart' as web;

/// Vigia do desenho do painel no navegador.
///
/// O painel web desenha com WebGL. Quando o processo de GPU do navegador cai (driver de vídeo,
/// suspensão do computador, acesso remoto), o Flutter recria o contexto e segue; mas, depois de
/// algumas quedas, o navegador bloqueia o WebGL da página e o Flutter fica sem onde desenhar: a
/// tela congela no último quadro, embora o painel continue funcionando por baixo. Ao recarregar,
/// o Flutter percebe o bloqueio e passa a desenhar pela CPU.
///
/// O vigia percebe o travamento pelas medições de quadro do motor, que só chegam depois que um
/// quadro termina de ser desenhado: quadros montados e nenhum terminado. Como as medições saem
/// em lotes, na suspeita ele pede um quadro novo e só conclui que travou se esse quadro também
/// não terminar. Com a página oculta (aba em segundo plano, janela minimizada) nada é conferido.
abstract final class VigiaDoDesenho {
  /// Sem medições por este tempo depois de um quadro novo pedido de propósito: travou.
  static const _prazo = Duration(seconds: 6);

  /// Um quadro sem medição há este tempo vira suspeita.
  static const _espera = Duration(milliseconds: 1500);

  /// No máximo este número de recargas automáticas em [_janelaRecargas].
  static const _limiteRecargas = 3;
  static const _janelaRecargas = Duration(minutes: 10);

  static const _chaveRecargas = 'baiacu.painel.recargas';
  static const _chaveAviso = 'baiacu.painel.recarregado';

  static final Stopwatch _relogio = Stopwatch();
  static int _ultimoQuadro = 0;
  static int _ultimoDesenho = 0;
  static int? _suspeita;
  static Timer? _conferencia;

  static int get _agora => _relogio.elapsedMilliseconds;

  static void iniciar() {
    if (_conferencia != null) return;
    _relogio.start();
    final binding = SchedulerBinding.instance;
    binding.addTimingsCallback((_) {
      _ultimoDesenho = _agora;
      _suspeita = null;
    });
    binding.addPersistentFrameCallback((_) => _ultimoQuadro = _agora);
    _conferencia = Timer.periodic(
      const Duration(seconds: 2),
      (_) => _conferir(),
    );
  }

  static void _conferir() {
    if (web.document.visibilityState != 'visible') {
      _suspeita = null;
      return;
    }
    if (_ultimoQuadro <= _ultimoDesenho) {
      _suspeita = null;
      return;
    }
    final agora = _agora;
    final suspeita = _suspeita;
    if (suspeita == null) {
      if (agora - _ultimoQuadro < _espera.inMilliseconds) return;
      // O último quadro pode só estar esperando o próximo lote: um quadro novo, desenhado,
      // envia as medições pendentes.
      _suspeita = agora;
      SchedulerBinding.instance.scheduleFrame();
      return;
    }
    if (_ultimoQuadro > suspeita && agora - suspeita >= _prazo.inMilliseconds) {
      _recarregar();
    }
  }

  static void _recarregar() {
    _conferencia?.cancel();
    final armazenamento = web.window.sessionStorage;
    final agora = DateTime.now().millisecondsSinceEpoch;
    final anteriores = (armazenamento.getItem(_chaveRecargas) ?? '')
        .split(',')
        .map(int.tryParse)
        .whereType<int>()
        .where((quando) => agora - quando < _janelaRecargas.inMilliseconds)
        .toList();
    if (anteriores.length >= _limiteRecargas) {
      _avisoNaPagina();
      return;
    }
    armazenamento.setItem(_chaveRecargas, [...anteriores, agora].join(','));
    armazenamento.setItem(_chaveAviso, '1');
    web.console.warn(
      'Baiacu (WEB): o desenho da tela parou; recarregando a página.'.toJS,
    );
    web.window.location.reload();
  }

  /// Recarregar já não resolveu: o aviso vai em HTML, por cima da imagem congelada.
  static void _avisoNaPagina() {
    final aviso = web.HTMLDivElement()
      ..textContent =
          'A tela do painel parou de atualizar e recarregar não resolveu. Feche esta aba e abra o painel de novo; se continuar, reinicie o navegador.';
    aviso.style
      ..position = 'fixed'
      ..top = '0'
      ..left = '0'
      ..right = '0'
      ..zIndex = '2147483647'
      ..padding = '14px 20px'
      ..background = '#B3261E'
      ..color = '#FFFFFF'
      ..font = '15px "Segoe UI", sans-serif'
      ..textAlign = 'center';
    web.document.body?.append(aviso);
  }

  /// A página foi recarregada pelo vigia (vale uma vez: o aviso é consumido).
  static bool foiRecarregado() {
    final armazenamento = web.window.sessionStorage;
    final marcado = armazenamento.getItem(_chaveAviso) == '1';
    armazenamento.removeItem(_chaveAviso);
    return marcado;
  }
}
