/// Conferência da data e da hora: a nota leva a data do relógio do computador que a monta (este,
/// ou o do servidor no Modo Cliente e no navegador). O núcleo busca a hora certa
/// (`relogio.conferir`) alguns segundos depois de entrar e de hora em hora; com o relógio errado,
/// a faixa abaixo do ambiente avisa e a confirmação da emissão repete o aviso. Nada aqui muda o
/// relógio nem as datas da nota.
library;

import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show kIsWeb, visibleForTesting;
import 'package:flutter/material.dart';

import '../kit/flet.dart';
import '../kit/formatos.dart' show diaBr;
import '../kit/tabela.dart' show estiloBotaoDaLinha;
import 'app.dart';
import 'sistema.dart' show abrirAjusteDaHora;

/// A partir desta diferença o relógio está errado (o mesmo limite do núcleo, relogio.rs).
const limiteDoRelogio = Duration(minutes: 1);

/// Fusos do Brasil: de UTC−5 (Acre) a UTC−2 (Fernando de Noronha).
bool _fusoDoBrasil(int minutos) => minutos >= -5 * 60 && minutos <= -2 * 60;

String _fuso(int minutos) {
  final m = minutos.abs();
  return 'UTC${minutos < 0 ? '−' : '+'}${'${m ~/ 60}'.padLeft(2, '0')}:${'${m % 60}'.padLeft(2, '0')}';
}

/// "5 min", "3 h 12 min", "2 dias e 4 h".
@visibleForTesting
String tempoPorExtenso(Duration d) {
  d = d.abs();
  if (d.inDays > 0) {
    final dias = d.inDays == 1 ? '1 dia' : '${d.inDays} dias';
    final horas = d.inHours % 24;
    return horas == 0 ? dias : '$dias e $horas h';
  }
  final minutos = d.inMinutes % 60;
  if (d.inHours == 0) return '$minutos min';
  return minutos == 0 ? '${d.inHours} h' : '${d.inHours} h $minutos min';
}

/// Um relógio errado: o deste computador ou o do servidor.
class ProblemaRelogio {
  final String tipo;
  final bool deste;
  final Duration diferenca;
  final String texto;
  const ProblemaRelogio(this.tipo, this.texto, {required this.deste, this.diferenca = Duration.zero});

  /// O mesmo problema de antes (dispensado ou já registrado): a diferença não mudou.
  bool mesmoQue(ProblemaRelogio o) =>
      tipo == o.tipo && deste == o.deste && (diferenca - o.diferenca).abs() < const Duration(minutes: 2);
}

/// O resultado de uma conferência.
class HoraConferida {
  /// Quanto o relógio de quem monta a nota está à frente da hora certa (nulo: sem resposta).
  final Duration? host;

  /// O mesmo para o relógio desta tela. Sem a hora certa, a comparação é com o servidor.
  final Duration? tela;
  final int fusoHost, fusoTela;

  /// Quem monta a nota é o servidor.
  final bool remoto;
  final String fonte;

  const HoraConferida({
    required this.host,
    required this.tela,
    required this.fusoHost,
    required this.fusoTela,
    required this.remoto,
    this.fonte = '',
  });

  /// `agora` e `levou`: o relógio da tela ao receber a resposta e a demora do pedido, medida sem
  /// depender do relógio. Na rede, metade da demora é a volta da resposta.
  factory HoraConferida.de(Map r, {required DateTime agora, required Duration levou, required bool remoto}) {
    final noHost = (r['agora'] as num).toInt();
    final certa = (r['certa'] as num?)?.toInt();
    final consulta = (r['levou_ms'] as num?)?.toInt() ?? 0;
    final rede = levou.inMilliseconds - consulta;
    final volta = remoto && rede > 0 ? rede ~/ 2 : 0;
    final host = certa == null ? null : Duration(milliseconds: noHost - certa);
    return HoraConferida(
      host: host,
      tela: remoto
          ? Duration(milliseconds: agora.millisecondsSinceEpoch - (certa ?? noHost) - volta)
          : host,
      fusoHost: (r['fuso'] as num?)?.toInt() ?? -180,
      fusoTela: agora.timeZoneOffset.inMinutes,
      remoto: remoto,
      fonte: '${r['fonte'] ?? ''}',
    );
  }

  /// O que está errado, o mais grave para a nota primeiro. `agora`: o relógio da tela.
  List<ProblemaRelogio> problemas(DateTime agora) {
    final certa = agora.toUtc().subtract(tela ?? Duration.zero);
    return [
      if (remoto && host != null) ?_problema(host!, fusoHost, certa, deste: false),
      if (remoto && host == null) ?_soFuso(fusoHost, deste: false),
      if (remoto && host == null && tela!.abs() >= limiteDoRelogio)
        ProblemaRelogio(
          'divergem',
          'O relógio deste computador está ${_sentido(tela!)} em relação ao do servidor, e não deu '
              'para consultar a hora certa. Confira a hora dos dois antes de emitir.',
          deste: true,
          diferenca: tela!,
        )
      else if (tela != null)
        ?_problema(tela!, fusoTela, certa, deste: true)
      else
        ?_soFuso(fusoTela, deste: true),
    ];
  }

  static String _sentido(Duration d) => '${tempoPorExtenso(d)} ${d.isNegative ? 'atrasado' : 'adiantado'}';

  static String _dono(bool deste) => deste ? 'deste computador' : 'do servidor';

  static ProblemaRelogio? _soFuso(int fuso, {required bool deste}) => _fusoDoBrasil(fuso)
      ? null
      : ProblemaRelogio(
          'fuso',
          'O fuso horário ${_dono(deste)} está em ${_fuso(fuso)}, fora dos fusos do Brasil. A data '
              'e a hora da nota podem sair erradas. ${_oQueFazer(deste)}',
          deste: deste,
          diferenca: Duration(minutes: fuso),
        );

  static String _oQueFazer(bool deste) =>
      deste ? 'Acerte antes de emitir.' : 'Avise quem cuida do servidor antes de emitir.';

  ProblemaRelogio? _problema(Duration d, int fuso, DateTime certa, {required bool deste}) {
    if (d.abs() < limiteDoRelogio) return _soFuso(fuso, deste: deste);
    final marca = diaBr(certa.add(d).add(Duration(minutes: fuso)));
    // Com o fuso também errado, o dia certo é o de Brasília.
    final hoje = diaBr(certa.add(Duration(minutes: _fusoDoBrasil(fuso) ? fuso : -180)));
    final efeito = marca != hoje
        ? ' e marca $marca, mas hoje é $hoje. A nota sairia com a data errada.'
        : remoto && deste
        ? '. As datas sugeridas nas telas podem sair erradas.'
        : d.isNegative
        ? '. A nota sairia com a hora errada.'
        : '. A SEFIN recusa nota com a hora à frente da certa.';
    final outroFuso = _fusoDoBrasil(fuso) ? '' : ' O fuso horário também está errado (${_fuso(fuso)}).';
    return ProblemaRelogio(
      'hora',
      'O relógio ${_dono(deste)} está ${_sentido(d)}$efeito$outroFuso ${_oQueFazer(deste)}',
      deste: deste,
      diferenca: d,
    );
  }
}

class Relogio {
  Relogio(this.app);
  final App app;

  /// O relógio da tela (os testes trocam).
  DateTime Function() agora = DateTime.now;

  /// Espera entre as conferências: relógio certo, errado e sem resposta da internet.
  static const _certo = Duration(hours: 1);
  static const _errado = Duration(minutes: 5);
  static const _semResposta = Duration(minutes: 30);

  /// Quanto a confirmação da emissão espera por uma conferência que ainda não saiu.
  static const _esperaDaEmissao = Duration(seconds: 4);

  HoraConferida? conferida;

  /// Redesenha só a faixa.
  final ValueNotifier<int> tique = ValueNotifier(0);

  final List<ProblemaRelogio> _dispensados = [];
  List<ProblemaRelogio> _registrados = const [];

  /// Conta o tempo sem depender do relógio: mostra quando alguém mexe na hora (ou quando o
  /// computador volta da suspensão) entre uma conferência e outra.
  final Stopwatch _desde = Stopwatch();
  DateTime? _marcava;
  Duration _proxima = Duration.zero;
  Future<bool>? _emCurso;

  List<ProblemaRelogio> get problemas => conferida?.problemas(agora()) ?? const [];

  /// Os que a faixa mostra: os dispensados nesta sessão só voltam se a diferença mudar.
  List<ProblemaRelogio> get avisos => [
    for (final p in problemas)
      if (!_dispensados.any(p.mesmoQue)) p,
  ];

  void dispensar(ProblemaRelogio p) {
    _dispensados.add(p);
    registrar('Aviso de data e hora dispensado nesta sessão: ${p.texto}');
    tique.value++;
  }

  bool get _mexeramNaHora {
    final marcava = _marcava;
    return marcava != null &&
        (agora().difference(marcava) - _desde.elapsed).abs() > const Duration(seconds: 20);
  }

  bool get _naHora => _marcava == null || _desde.elapsed >= _proxima || _mexeramNaHora;

  /// Confere ao entrar e, a cada minuto, vê se já é hora de conferir de novo.
  void iniciar() {
    void passo() {
      if (_naHora) unawaited(conferir());
      app.agendar(const Duration(minutes: 1), passo);
    }

    app.agendar(const Duration(seconds: 8), passo);
  }

  /// Busca a hora certa. Devolve `false` se ninguém respondeu. Pedidos juntos usam a mesma busca.
  Future<bool> conferir() => _emCurso ??= _conferir().whenComplete(() => _emCurso = null);

  Future<bool> _conferir() async {
    final levou = Stopwatch()..start();
    HoraConferida? nova;
    try {
      final r = await chamar<Map>('relogio.conferir');
      levou.stop();
      nova = HoraConferida.de(r, agora: agora(), levou: levou.elapsed, remoto: kIsWeb || Nucleo.modoCliente);
    } catch (e) {
      // Servidor de uma versão anterior, conexão caída: o programa segue como antes.
      registrar('Conferência da data e da hora: $e', nivel: 'warning');
    }
    if (app.encerrada) return false;
    final achou = nova?.host != null;
    // Sem a hora certa, o que já se sabia continua valendo, a não ser que tenham mexido na hora.
    final valeAnterior = !achou && conferida?.host != null && !_mexeramNaHora;
    if (nova != null && !valeAnterior) conferida = nova;
    _marcava = agora();
    _desde
      ..reset()
      ..start();
    final lista = problemas;
    _proxima = !achou ? _semResposta : (lista.isEmpty ? _certo : _errado);
    for (final p in lista) {
      if (!_registrados.any(p.mesmoQue)) registrar(p.texto, nivel: 'warning');
    }
    if (lista.isEmpty && _registrados.isNotEmpty) registrar('Data e hora acertadas.');
    _registrados = lista;
    tique.value++;
    return achou;
  }

  /// "Conferir de novo", na faixa.
  Future<void> conferirAPedido() async {
    final h = app.toastProgresso('Conferindo a data e a hora…');
    final achou = await conferir();
    if (app.encerrada) return;
    if (!achou) {
      app.toastFim(h, 'Não deu para consultar a hora certa agora. Confira a internet.', erro: true);
    } else if (problemas.isNotEmpty) {
      app.toastFim(h, problemas.first.texto, erro: true);
    } else {
      app.toastFim(h, 'Data e hora certas.');
    }
  }

  /// Os avisos para a confirmação da emissão (vazio: tudo certo). Se a conferência ainda não saiu,
  /// venceu ou alguém mexeu na hora, confere antes, sem segurar a emissão por mais de 4 s.
  Future<List<String>> antesDeEmitir() async {
    if (_naHora) {
      await conferir().timeout(_esperaDaEmissao, onTimeout: () => false);
    }
    return textos;
  }

  List<String> get textos => [for (final p in problemas) p.texto];

  /// Só no Windows: no navegador não há como abrir as configurações do computador.
  static bool get podeAcertar => !kIsWeb && Platform.isWindows;
}

/// A faixa do relógio errado, abaixo da do ambiente (uma para cada relógio).
class FaixaRelogio extends StatelessWidget {
  final App app;
  const FaixaRelogio({super.key, required this.app});

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int>(
    valueListenable: app.relogio.tique,
    builder: (context, _, _) {
      final avisos = app.relogio.avisos;
      if (avisos.isEmpty) return const SizedBox.shrink();
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [for (final p in avisos) _faixa(p)],
      );
    },
  );

  Widget _faixa(ProblemaRelogio p) => SecaoNaTrilha(
    chave: 'aviso-relogio-${p.deste}',
    nome: 'Aviso de data e hora',
    child: Ct(
      padding: const EdgeInsets.fromLTRB(16, 2, 8, 2),
      cor: corAviso,
      idLayout: 'Casca.faixaRelogio',
      child: lin(
        [
          const Ico(Icones.hora, cor: Colors.white, idLayout: 'Casca.faixaRelogio.icone'),
          Expanded(
            child: Tx(
              p.texto,
              cor: Colors.white,
              peso: FontWeight.w600,
              linhas: 2,
              corte: TextOverflow.ellipsis,
              dica: p.texto,
              largura: TamanhosAvisoRelogio.rotuloFaixa.largura,
              altura: TamanhosAvisoRelogio.rotuloFaixa.altura,
              idLayout: 'TamanhosAvisoRelogio.rotuloFaixa',
            ),
          ),
          if (p.deste && Relogio.podeAcertar)
            Botao.texto(
              'Acertar a hora',
              cor: Colors.white,
              dica: 'Abre as configurações de data e hora do Windows',
              aoClicar: () => abrirAjusteDaHora(app),
              largura: TamanhosAvisoRelogio.botaoAcertar.largura,
              altura: TamanhosAvisoRelogio.botaoAcertar.altura,
              idLayout: 'TamanhosAvisoRelogio.botaoAcertar',
            ),
          Botao.texto(
            'Conferir de novo',
            cor: Colors.white,
            dica: 'Busca a hora certa na internet e compara com a do computador',
            aoClicar: () => app.emSegundoPlano(app.relogio.conferirAPedido),
            largura: TamanhosAvisoRelogio.botaoConferir.largura,
            altura: TamanhosAvisoRelogio.botaoConferir.altura,
            idLayout: 'TamanhosAvisoRelogio.botaoConferir',
          ),
          BotaoIcone(
            Icons.close,
            cor: Colors.white,
            dica: 'Esconder o aviso até o programa ser aberto de novo',
            aoClicar: () => app.relogio.dispensar(p),
            estilo: estiloBotaoDaLinha,
            largura: TamanhosAvisoRelogio.botaoDispensar.largura,
            altura: TamanhosAvisoRelogio.botaoDispensar.altura,
            idLayout: 'TamanhosAvisoRelogio.botaoDispensar',
          ),
        ],
        espaco: 8,
        idLayout: 'Grupo.casca.faixaRelogio',
      ),
    ),
  );
}

/// O aviso dentro das confirmações de emissão (Emitir e lote).
class CaixaAvisoRelogio extends StatelessWidget {
  final String texto;
  const CaixaAvisoRelogio(this.texto, {super.key});

  @override
  Widget build(BuildContext context) => Ct(
    cor: Colors.orange.shade50,
    raio: BorderRadius.circular(6),
    borda: Border.all(color: Colors.orange.shade300, width: 1),
    padding: const EdgeInsets.fromLTRB(10, 6, 10, 6),
    idLayout: 'Emitir.confirmar.avisoRelogio',
    child: lin(
      [
        Ico(Icones.hora, tamanho: 20, cor: Colors.orange.shade900, idLayout: 'Emitir.confirmar.avisoRelogio.icone'),
        Expanded(
          child: Tx(
            texto,
            cor: Colors.orange.shade900,
            peso: FontWeight.w600,
            tam: Letra.apoio,
            largura: TamanhosAvisoRelogio.rotuloConfirmacao.largura,
            altura: TamanhosAvisoRelogio.rotuloConfirmacao.altura,
            idLayout: 'TamanhosAvisoRelogio.rotuloConfirmacao',
          ),
        ),
      ],
      espaco: 8,
      idLayout: 'Grupo.emitir.confirmar.avisoRelogio',
    ),
  );
}
