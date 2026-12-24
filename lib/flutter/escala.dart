/// Janela menor que o tamanho de referência: o programa INTEIRO encolhe por igual (textos,
/// botões, janelas, menus) para caber, até [escalaMinima]; daí para baixo quem resolve são as
/// barras de rolagem. Do tamanho de referência para cima nada muda.
///
/// É a mesma engrenagem da escala do monitor (125%, 150%…): a tela é montada como se a janela
/// fosse maior e desenhada reduzida. Como o Flutter desenha por vetor, o texto continua nítido
/// e não há custo a mais por quadro.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

/// Área útil da janela (em pontos) a partir da qual a tela é desenhada no tamanho natural: um
/// pouco menos que a janela maximizada num monitor de 1920 × 1080 a 125%.
const larguraDeReferencia = 1500.0;
const alturaDeReferencia = 780.0;

/// Até onde a tela encolhe.
const escalaMinima = 0.75;

/// O fator de redução para uma janela de [janela] pontos (1 = tamanho natural). Anda de centésimo
/// em centésimo: arrastar a borda da janela não cria uma escala nova a cada pixel.
double escalaPara(Size janela) {
  if (janela.isEmpty || !janela.isFinite) return 1;
  final cabe = math.min(janela.width / larguraDeReferencia, janela.height / alturaDeReferencia);
  return ((cabe * 100).floorToDouble() / 100).clamp(escalaMinima, 1.0);
}

/// Quando rodar as tarefas de prioridade baixa (`scheduleTask` com `Priority.idle`: medir os
/// catálogos e os municípios logo depois de entrar, por exemplo).
///
/// A regra padrão do Flutter só as roda sem nenhuma chamada de quadro pendente
/// (`transientCallbackCount == 0`). Mas a camada das dicas e menus (`OverlayPortal`, Flutter
/// 3.47.7, `_RenderLayoutBuilder.performLayout` em widgets/overlay.dart) deixa, a cada desenho,
/// uma chamada "para o próximo quadro" SEM pedir quadro (`scheduleNewFrame: false`). Com uma dica
/// aberta e a tela parada, a contagem fica em 1 para sempre, a tarefa nunca roda e o Flutter
/// tenta de novo em laço (`Timer.run`) a 100% da CPU. No Windows cada tentativa posta uma
/// mensagem na fila da janela, e mensagem postada passa na frente do mouse: a janela congela com
/// a dica aberta. Foi o travamento de 18/12/2026 (a dica do botão Vincular pagamento sob o cursor,
/// logo depois do login, com o aquecimento dos catálogos na fila); o Topaz OFD/Warsaw aparecia na
/// pilha só porque intercepta GetMessage/PeekMessage/PostMessage de todos os programas.
///
/// Aqui a espera só vale com um quadro de fato pedido (uma animação andando): sem quadro pedido,
/// a chamada pendente é órfã e a tarefa roda. Com a janela minimizada (quadros desligados) vale o
/// mesmo, em vez de girar à toa. Com uma animação de verdade o Flutter ainda gira em `Timer.run`
/// até ela acabar: por isso o nosso trabalho de fundo usa [quandoOcioso], não `scheduleTask`.
bool estrategiaDeTarefas({required int priority, required SchedulerBinding scheduler}) {
  if (_animacaoAndando(scheduler)) {
    return priority >= Priority.animation.value;
  }
  return true;
}

/// Uma animação está andando: há chamada de quadro pendente E um quadro pedido. Só a chamada,
/// sem quadro pedido, é a órfã das dicas e menus (ver [estrategiaDeTarefas]).
bool _animacaoAndando(SchedulerBinding s) => s.transientCallbackCount > 0 && s.hasScheduledFrame;

/// Trabalho em fatias para "quando a tela estiver parada": medir os catálogos, montar o índice
/// de municípios. [fatia] faz um pedaço curto (uns 2,5 ms) e devolve `true` se ainda há trabalho.
///
/// No lugar de `scheduleTask(Priority.idle)`: com uma animação andando (um anel girando, por
/// exemplo) o Flutter faz aquela tarefa esperar tentando de novo em `Timer.run`, a 100% da CPU e,
/// no Windows, sem deixar o mouse passar até a animação acabar (com o anel sempre à vista, nunca).
/// Aqui a espera é parada, com prazo: animação andando, a fatia tenta de novo daqui a
/// [_esperaAnimacao]. Entre uma fatia e outra fica uma folga ([_folgaEntreFatias]) em que a fila
/// da janela esvazia, e o mouse e o teclado passam mesmo sem animação nenhuma.
void quandoOcioso(bool Function() fatia) {
  tarefasOciosasPendentes++;
  Timer(_folgaEntreFatias, () => _fatiaQuandoOcioso(fatia));
}

/// Trabalhos de [quandoOcioso] que ainda não terminaram (para os testes e para o diagnóstico).
int tarefasOciosasPendentes = 0;

const _folgaEntreFatias = Duration(milliseconds: 4);
const _esperaAnimacao = Duration(milliseconds: 50);

void _fatiaQuandoOcioso(bool Function() fatia) {
  if (_animacaoAndando(SchedulerBinding.instance)) {
    Timer(_esperaAnimacao, () => _fatiaQuandoOcioso(fatia));
    return;
  }
  var mais = false;
  try {
    mais = fatia();
  } catch (erro, pilha) {
    FlutterError.reportError(
      FlutterErrorDetails(
        exception: erro,
        stack: pilha,
        library: 'escala.dart',
        context: ErrorDescription('numa fatia de quandoOcioso'),
      ),
    );
  }
  if (mais) {
    Timer(_folgaEntreFatias, () => _fatiaQuandoOcioso(fatia));
  } else {
    tarefasOciosasPendentes--;
  }
}

/// A ligação do Flutter com a janela, com a redução embutida: a tela é montada e desenhada na
/// densidade do monitor vezes o fator, e o ponteiro (que chega na escala da janela) é trazido
/// para a da tela. Tudo o que está dentro — cliques, menus, janelas — vive numa escala só.
/// Também troca a regra das tarefas de prioridade baixa ([estrategiaDeTarefas]).
class LigacaoComEscala extends WidgetsFlutterBinding {
  /// O fator em vigor (1 = tamanho natural).
  static double escala = 1;

  /// No lugar de `WidgetsFlutterBinding.ensureInitialized()`, antes de qualquer outra coisa.
  static void iniciar() {
    LigacaoComEscala();
  }

  @override
  void initInstances() {
    super.initInstances();
    schedulingStrategy = estrategiaDeTarefas;
  }

  @override
  ViewConfiguration createViewConfigurationFor(RenderView renderView) {
    final real = super.createViewConfigurationFor(renderView);
    final janela = real.logicalConstraints;
    final fator = janela.isTight ? escalaPara(janela.biggest) : 1.0;
    escala = fator;
    if (fator == 1) return real;
    final densidade = real.devicePixelRatio * fator;
    return ViewConfiguration(
      physicalConstraints: real.physicalConstraints,
      logicalConstraints: real.physicalConstraints / densidade,
      devicePixelRatio: densidade,
    );
  }

  @override
  void handlePointerEvent(PointerEvent event) {
    final fator = escala;
    super.handlePointerEvent(
      fator == 1 ? event : event.copyWith(position: event.position / fator, delta: event.delta / fator),
    );
  }
}

/// Informa ao que está dentro o tamanho e a densidade em que a tela está de fato desenhada (sem
/// isto valeriam os da janela, e uma janela do programa se acharia sem espaço).
class NaEscala extends StatelessWidget {
  const NaEscala({super.key, required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final real = MediaQuery.of(context);
    final fator = escalaPara(real.size);
    return MediaQuery(
      data: fator == 1
          ? real
          : real.copyWith(size: real.size / fator, devicePixelRatio: real.devicePixelRatio * fator),
      child: child,
    );
  }
}
