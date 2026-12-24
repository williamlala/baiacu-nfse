/// O programa depois do acesso: quem está logado, o prestador em uso, as janelas abertas,
/// os avisos do rodapé e os registros da sessão. As telas falam com o núcleo e entre si por
/// aqui.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../acesso/acesso.dart';
import '../diagnostico.dart';
import '../kit/arquivos.dart' show aoEscolherArquivoGrande;
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/menu_suspenso.dart' show menusAbertos;
import '../kit/tamanhos_arquivo.dart';
import '../nucleo.dart';
import '../tema.dart';
import '../permissoes.dart';
import 'codigo_autorizacao.dart' show tamanhoCodigo;
import 'dialogo.dart';
import 'reconexao.dart';
import 'relogio.dart';

export '../acesso/acesso.dart' show Usuario;
export '../nucleo.dart' show ErroNucleo, Nucleo, SemEmbrulho, desembrulhar;
export 'dialogo.dart';

const ambProducao = '1';
const ambHomologacao = '2';
const ambRotulos = {ambProducao: 'Produção', ambHomologacao: 'Homologação'};

/// Cores do cabeçalho da autorização por senha, por nível exigido.
const corSenhaNivel = <int, Color>{
  1: Color(0xFFB8860B),
  2: Color(0xFFE8730C),
  3: Color(0xFFB22222),
  4: Color(0xFF7B1FA2),
};

Color corDoNivel(int nivel) => corSenhaNivel[nivel] ?? Colors.indigo.shade700;

/// Termina o processo depois de a saída ter sido confirmada e arrumada: o núcleo para de
/// responder, a janela some na hora e o runner desmonta o motor do Flutter fora de qualquer
/// callback do Windows (antes, sair travava alguns segundos e terminava com c000041d).
Future<void> encerrarProcesso() async {
  Nucleo.encerrar();
  try {
    if (await const MethodChannel('baiacu/janela').invokeMethod<bool>('encerrar') == true) {
      return;
    }
  } catch (_) {
    // Runner sem "encerrar" (modo de teste): sai direto.
  }
  exit(0);
}

// --------------------------------------------------------------------------- //
// Núcleo: atalhos
// --------------------------------------------------------------------------- //
/// Chamada que responde na hora (leituras e gravações locais, sem rede).
T ja<T>(String metodo, [Map<String, Object?> args = const {}]) =>
    Nucleo.ja<T>(metodo, args);

Map<String, dynamic> jaMapa(
  String metodo, [
  Map<String, Object?> args = const {},
]) => Map<String, dynamic>.from(Nucleo.ja<Map>(metodo, args));

List<Map<String, dynamic>> jaLista(
  String metodo, [
  Map<String, Object?> args = const {},
]) => [
  for (final v in Nucleo.ja<List>(metodo, args))
    Map<String, dynamic>.from(v as Map),
];

List<(String, String)> jaPares(
  String metodo, [
  Map<String, Object?> args = const {},
]) => [
  for (final v in Nucleo.ja<List>(metodo, args))
    ((v as List)[0] as String, v[1] as String),
];

/// Chamada que vai ao servidor no modo cliente: responde na hora no modo normal e com um
/// Future no cliente e no navegador (ver [Nucleo.agora]).
///
/// Num clique, `await agora(...)` basta (no modo normal o resto roda antes do próximo
/// quadro). No que roda ao abrir uma tela, ao trocar de prestador ou ao escolher cliente e
/// serviço, use `final v = agora(...); final x = v is Future<T> ? await v : v;` (ou
/// [agoraJuntas]): no modo normal nada espera, e a tela sai no mesmo passo de sempre.
FutureOr<T> agora<T>(String metodo, [Map<String, Object?> args = const {}]) =>
    Nucleo.agora<T>(metodo, args);

/// Aplica [f] ao valor de [agora] sem criar espera no modo normal.
FutureOr<R> _depois<T, R>(FutureOr<T> valor, R Function(T) f) =>
    valor is Future<T> ? valor.then(f) : f(valor);

/// Encadeia uma leitura em outra ([f] pode também ir ao servidor): valor pronto segue na hora,
/// no mesmo passo; só o que vem da rede espera.
FutureOr<R> emSeguida<T, R>(FutureOr<T> valor, FutureOr<R> Function(T) f) =>
    valor is Future<T> ? valor.then(f) : f(valor);

FutureOr<Map<String, dynamic>> agoraMapa(
  String metodo, [
  Map<String, Object?> args = const {},
]) => _depois(Nucleo.agora<Map>(metodo, args), Map<String, dynamic>.from);

FutureOr<List<Map<String, dynamic>>> agoraLista(
  String metodo, [
  Map<String, Object?> args = const {},
]) => _depois(
  Nucleo.agora<List>(metodo, args),
  (lista) => [for (final v in lista) Map<String, dynamic>.from(v as Map)],
);

FutureOr<List<(String, String)>> agoraPares(
  String metodo, [
  Map<String, Object?> args = const {},
]) => _depois(
  Nucleo.agora<List>(metodo, args),
  (lista) => [
    for (final v in lista) ((v as List)[0] as String, v[1] as String),
  ],
);

/// Várias leituras de [agora] juntas. Todas prontas (modo normal, operações locais): a lista
/// sai na hora e quem chama continua no mesmo passo, sem microtarefa. Se alguma vai ao
/// servidor: um Future com todas, que correm em paralelo.
FutureOr<List<Object?>> agoraJuntas(List<FutureOr<Object?>> leituras) =>
    leituras.any((l) => l is Future)
        ? Future.wait<Object?>([for (final l in leituras) Future.value(l)])
        : leituras;

/// Chamada demorada (rede, certificado, arquivos grandes): roda fora da tela.
Future<T> chamar<T>(
  String metodo, [
  Map<String, Object?> args = const {},
  void Function(Object?)? aoAvisar,
]) => Nucleo.chamarAcompanhando<T>(metodo, args, aoAvisar: aoAvisar);

Future<void> _registrosPendentes = Future<void>.value();
Future<void> registrar(
  String msg, {
  String nivel = 'info',
  String nome = 'gui',
}) {
  return _registrosPendentes = _registrosPendentes.then((_) async {
    try {
      await Nucleo.chamar<Object?>('registro.registrar', {
        'nome': nome,
        'nivel': nivel,
        'msg': msg,
      });
    } catch (e) {
      debugPrint('Falha ao registrar evento: $e');
    }
  });
}

/// O nível do log decide o que a tela grava: o diagnóstico (debug) e a trilha da tela (só em
/// "Debug + trilha da tela"). No modo cliente vale o nível do servidor, onde o log fica.
Future<void> lerNivelDoLog() async {
  try {
    aplicarNivelDoLog(await chamar<String>('registro.nivel'));
  } catch (_) {
    // Sem resposta (núcleo ainda fechado, servidor de versão anterior): fica como estava.
  }
}

/// A trilha e o diagnóstico da tela seguem o nível ("normal", "debug" ou "debug_trilha").
void aplicarNivelDoLog(String nivel) {
  Trilha.gravando = nivel == 'debug_trilha';
  Diagnostico.seguirNivel(nivel);
}

/// Rótulo do campo de busca das telas de notas (o núcleo é quem sabe por onde a busca procura).
final String rotuloDaBusca = ja<String>('busca.rotulo');

String formatarDocumento(String doc) =>
    ja<String>('texto.format_documento', {'valor': doc});
String soDoc(String s) => ja<String>('texto.only_doc', {'valor': s});
String soDigitos(String s) => s.replaceAll(RegExp(r'[^0-9]'), '');

// --------------------------------------------------------------------------- //
// Avisos do rodapé e registros da sessão
// --------------------------------------------------------------------------- //
class Registro {
  Registro(this.msg, this.erro, this.progresso, this.lido)
    : ts = DateTime.now();
  String msg;
  bool erro;

  /// Informação que pede atenção (amarelo), não é erro.
  bool aviso = false;
  bool progresso;
  bool lido;
  DateTime ts;
}

/// Cor das informações que pedem atenção mas não são erro (a mesma dos avisos em amarelo
/// das telas): o erro é vermelho e o aviso comum, cinza-escuro.
final corAviso = Colors.orange.shade800;
const metaMinimizarAoFechar = 'ui.minimizar_ao_fechar';

class AcessoRestrito extends StatelessWidget {
  const AcessoRestrito({super.key, required this.aoAutorizar});
  final VoidCallback aoAutorizar;

  @override
  Widget build(BuildContext context) => Center(
    child: Botao.contorno(
      'Autorizar acesso',
      icone: Icons.lock_outline,
      aoClicar: aoAutorizar,
      idLayout: 'AcessoRestrito.botaoAutorizar',
    ),
  );
}

class Aviso {
  Aviso(this.msg, {this.erro = false, this.progresso = false});
  String msg;
  bool erro;

  /// Informação que pede atenção (amarelo), não é erro.
  bool aviso = false;
  bool progresso;
  bool feito = false;
  Registro? registro;
}

/// Uma das telas do programa. Todas ficam montadas o tempo todo e só uma está à vista:
/// redesenhar uma tela guardada é trabalho que ninguém vê, então o pedido fica anotado e é
/// atendido quando ela volta a ser a da vez (entrar numa tela sempre a redesenha).
mixin TelaGuardada<T extends StatefulWidget> on State<T> {
  App get app;

  /// Índice de navegação desta tela.
  int get indiceDaTela;

  void redesenhar() {
    if (!mounted || app.navAtual != indiceDaTela) return;
    setState(() {});
  }
}

class App {
  App(this.usuario, {
    required this.aoSair,
    required this.aoMudarAparencia,
    this.sairDoServidor,
  }) {
    _iniciar();
  }

  App._paraConectar(this.usuario, {
    required this.aoSair,
    required this.aoMudarAparencia,
    required this.sairDoServidor,
  });

  static Future<App> conectar(
    Usuario usuario, {
    required VoidCallback aoSair,
    required VoidCallback aoMudarAparencia,
    required Future<void> Function() sairDoServidor,
  }) async {
    final app = App._paraConectar(usuario,
      aoSair: aoSair,
      aoMudarAparencia: aoMudarAparencia,
      sairDoServidor: sairDoServidor,
    );
    final dados = await (
      chamar<Map<String, dynamic>>('permissoes.carregar'),
      chamar<Map<String, dynamic>>('aparencia.carregar'),
      chamar<List>('cadastro.list_prestadores'),
      chamar<String>('cadastro.ultimo_prestador', {'usuario_id': usuario.id}),
      _lerRegrasServidor(),
    ).wait.semEmbrulho;
    app.regrasServidor = dados.$5;
    final disponiveis = dados.$3.cast<Map<String, dynamic>>();
    // A listagem do núcleo já vem filtrada pelos vínculos do operador.
    app._usarEntrada(dados.$1, dados.$2, disponiveis, dados.$4);
    final p = app.prestador;
    final escopo = {if (p.isNotEmpty) 'prestador': p};
    final preferencias = await (
      p.isEmpty ? Future.value('') : chamar<String>('cadastro.active_cert', escopo),
      p.isEmpty ? Future.value(ambProducao) : chamar<String>('cadastro.get_ambiente', escopo),
      Preferencias.ler('ui.pdf_nativo', prestador: p),
      Preferencias.ler(metaMinimizarAoFechar, prestador: p),
      chamar<String?>('usuarios.get_foto', {'usuario_id': usuario.id}),
    ).wait.semEmbrulho;
    app.cert = preferencias.$1;
    app.ambiente = p.isEmpty ? preferencias.$2 : app.ambienteDoCliente(p, preferencias.$2);
    app.pdfNativo = preferencias.$3 != '0';
    app.minimizarAoFechar = preferencias.$4 == '1';
    app._usarFoto(preferencias.$5);
    HardwareKeyboard.instance.addHandler(app._tecla);
    app.aoTrocarPrestador.add(app.acompanharServidor);
    app.acompanharServidor();
    return app;
  }

  final Future<void> Function()? sairDoServidor;

  StreamSubscription<Map<String, dynamic>>? _eventosServidor;
  AvisoReconexao? _avisoReconexao;

  void acompanharServidor() {
    final anterior = _eventosServidor;
    if (anterior != null) unawaited(anterior.cancel());
    final canal = Nucleo.servidor;
    if (canal == null || encerrada) return;
    if (!identical(_avisoReconexao?.canal, canal)) {
      _avisoReconexao?.descartar();
      _avisoReconexao = AvisoReconexao(this, canal);
    }
    _eventosServidor = canal.eventos.listen((evento) {
      if (encerrada || !identical(canal, Nucleo.servidor)) return;
      // "reconectado": a conexão caiu e voltou; o que mudou nesse tempo não chegou como aviso.
      if (evento['evento'] == 'recarregar' ||
          evento['evento'] == 'reconectado' ||
          evento['evento'] == 'tomador_alterado' ||
          evento['evento'] == 'tomadores_alterados') {
        clientesMudaram();
      }
      if (evento['evento'] == 'tabelas_alteradas' ||
          evento['evento'] == 'reconectado') {
        unawaited(buscarTabelasDoServidor());
      }
      // Outro computador mudou os pagamentos deste prestador (ou pode ter mudado, durante a queda).
      if (evento['evento'] == 'pagamentos_alterados' ||
          evento['evento'] == 'recarregar' ||
          evento['evento'] == 'reconectado') {
        pagamentosMudaram();
      }
    });
    if (!_tabelasPedidas) {
      _tabelasPedidas = true;
      unawaited(buscarTabelasDoServidor());
    }
    final p = prestador;
    unawaited(canal.chamar<Object?>(
      p.isEmpty ? 'parar' : 'acompanhar',
      {if (p.isNotEmpty) 'prestador': p},
    ).catchError((Object _) => null));
  }

  Usuario usuario;

  /// Volta para as telas de acesso.
  final VoidCallback aoSair;

  /// As cores de superfície mudaram: o tema do programa inteiro é refeito.
  final VoidCallback aoMudarAparencia;

  // ---- estado ------------------------------------------------------------------ //
  String prestador = '';
  String cert = '';
  String ambiente = ambProducao;

  /// A faixa do topo diz "AMBIENTE: PRODUÇÃO" (Configurações › Personalização)? Sem isso ela fica
  /// lisa, num tom mais escuro do fundo. A de homologação avisa sempre.
  bool tarjaProducao = true;

  /// A faixa do topo está lisa: em produção, para quem escolheu não ver o aviso.
  bool get faixaLisa => !tarjaProducao && ambiente == ambProducao;

  void _lerTarjaProducao() {
    try {
      tarjaProducao = Preferencias.lerJa(chaveDoUsuario(metaTarjaProducao, usuario.id)) != '0';
    } catch (_) {
      tarjaProducao = true;
    }
  }
  bool semPrestador = false;
  bool pdfNativo = true;
  bool minimizarAoFechar = false;
  int navAtual = 0;

  /// A tela que acabou de sair, ainda com as animações ligadas por um instante (ver [irPara]).
  int? navSaindo;
  Timer? _saida;
  bool encerrada = false;

  /// Trabalhos em segundo plano em curso (emissão, e-mail, sincronização, exportação…).
  int trabalhos = 0;

  /// Config de e-mail do prestador em uso, em cache (a Consulta consulta por LINHA).
  Map<String, dynamic>? emailCfg;
  String? emailCfgPrest;

  // ---- Cofre: sincronização automática (o cartão das Configurações lê e muda) --------- //
  /// Preferências de sincronização em uso (ambientes, automática, prestadores, intervalo).
  Map<String, dynamic> autoCfg = {};

  /// Regras do Baiacu NFS-e Server (modo cliente): ambiente fixo e sincronização do Cofre.
  Map<String, dynamic> regrasServidor = const {};

  /// O servidor mantém ambiente, série e número iguais em todos os computadores.
  bool get ambienteFixo => Nucleo.modoCliente && regrasServidor['ambiente_fixo'] == true;

  /// Os computadores podem pedir a sincronização do Cofre (no modo normal, sempre).
  bool get sincronizacaoManual =>
      !Nucleo.modoCliente || regrasServidor['sincronizacao_manual'] != false;

  static Future<Map<String, dynamic>> _lerRegrasServidor() async {
    if (!Nucleo.modoCliente) return const {};
    try {
      return Map<String, dynamic>.from(await chamar<Map>('servidor.regras'));
    } catch (_) {
      return const {};
    }
  }

  /// Relê as regras do servidor (o administrador pode tê-las mudado com o Baiacu aberto).
  Future<void> atualizarRegrasServidor() async {
    if (!Nucleo.modoCliente) return;
    final novas = await _lerRegrasServidor();
    if (novas.isEmpty || encerrada) return;
    final mudou = '$novas' != '$regrasServidor';
    regrasServidor = novas;
    if (mudou && prestador.isNotEmpty) {
      final prest = prestador;
      final String doServidor;
      try {
        doServidor = await agora<String>('cadastro.get_ambiente', {'prestador': prest});
      } catch (e) {
        registrar('Não foi possível reler o ambiente do prestador: $e', nivel: 'warning');
        return;
      }
      if (encerrada || prestador != prest) return;
      ambiente = ambienteDoCliente(prest, doServidor);
      atualizar();
    }
  }

  /// No modo cliente, cada computador escolhe o próprio ambiente (guardado nesta instalação),
  /// a não ser que o servidor o tenha fixado. `doServidor` é o gravado no prestador.
  String ambienteDoCliente(String prest, String doServidor) {
    if (!Nucleo.modoCliente || ambienteFixo) return doServidor;
    try {
      final local = Preferencias.lerJa('ambiente.$prest');
      if (local == ambProducao || local == ambHomologacao) return local;
    } catch (_) {
      // Sem preferência legível: vale o do servidor.
    }
    return doServidor;
  }

  /// Resultado da última rodada automática e quando é a próxima.
  final Map<String, dynamic> autoEstado = {
    'texto': '',
    'falhas': 0,
    'tentar_em': 0.0,
    'rodando': false,
  };

  /// Prestadores em exclusão (a sincronização em curso deles não anuncia resultado).
  final Set<String> cofreApagando = {};

  /// Época (segundos) da próxima sincronização automática.
  double Function()? cofreProxima;

  /// Refaz o texto de situação ao lado do botão Sincronizar.
  VoidCallback? cofreAtualizarSituacao;

  /// Confere o banco de notas e o recupera da cópia de segurança se preciso.
  Future<void> Function()? cofreCuidar;

  /// A Emitir recarrega o serviço aberto (os percentuais herdados do prestador mudaram).
  VoidCallback? tributosDoPrestadorMudaram;

  /// A Emitir abre com um cliente escolhido (o documento), se não houver nota começada nela.
  ValueChanged<String>? emitirPara;

  /// A nota de [resposta] (o resultado de uma chamada ou o erro dela) perdeu o efeito e tinha pagamentos
  /// vinculados: diz onde eles ficaram.
  void avisarPendencias(Object? resposta) {
    final dados = resposta is ErroNucleo ? resposta.dados : resposta;
    if (dados is! Map || dados['pagamentos_pendentes'] != true) return;
    toast(
      'Os pagamentos vinculados à nota foram para Pagamentos › PENDÊNCIAS. Decida lá o que fazer com eles.',
    );
  }

  /// Cor de fundo em PRÉVIA (Personalização, enquanto a barra é arrastada): só o fundo
  /// geral muda, sem trocar o tema. Nulo = a cor do tema.
  final ValueNotifier<String?> fundoPrevia = ValueNotifier(null);

  /// Há uma sincronização do Cofre em curso (manual ou automática)?
  bool Function()? cofreSincronizando;

  /// Para a sincronização em curso do Cofre.
  VoidCallback? cofreCancelarSinc;

  FutureOr<List> paresCofre() => agora<List>('cofre.alvos', {
    'prestador_em_uso': prestador,
    // No modo cliente, o servidor usa o ambiente em que este computador está.
    if (Nucleo.modoCliente) 'ambiente_em_uso': ambiente,
  });

  /// O cadastro de clientes mudou: caches caem e as listas das telas são refeitas.
  final List<VoidCallback> aoInvalidarClientes = [];
  void clientesMudaram() {
    for (final f in List.of(aoInvalidarClientes)) {
      f();
    }
    for (final f in List.of(recarregarTelas)) {
      f();
    }
  }

  /// As tabelas tributárias em uso (versão escolhida ou baixada) mudaram: as telas refazem as
  /// listas do IBS/CBS. A revisão sobe a cada mudança.
  final List<VoidCallback> aoMudarTabelas = [];
  int revisaoTabelas = 0;
  bool _tabelasPedidas = false;
  void tabelasMudaram() {
    revisaoTabelas++;
    for (final f in List.of(aoMudarTabelas)) {
      f();
    }
    atualizar();
  }

  /// Modo Cliente: usa as tabelas tributárias do servidor (este computador não baixa nada).
  /// Sem resposta, ficam as que vieram com o programa.
  Future<void> buscarTabelasDoServidor() async {
    try {
      final dados = await chamar<Object?>('catalogo.tabelas_em_uso');
      await chamar<Object?>('catalogo.usar_tabelas_do_servidor', {'dados': dados});
    } catch (_) {
      if (encerrada) return;
      toast(
        'Não foi possível receber as tabelas tributárias do servidor. As listas do IBS/CBS usam as que vieram com o programa.',
        erro: true,
      );
      return;
    }
    if (!encerrada) tabelasMudaram();
  }

  /// Os grupos mudaram (nomes/associações): filtros e caches que dependem deles caem.
  final List<VoidCallback> aoMudarGrupos = [];
  void gruposMudaram() {
    for (final f in List.of(aoMudarGrupos)) {
      f();
    }
    atualizar();
  }

  /// Um certificado do prestador entrou ou saiu (o próprio ou o de um procurador): o ativo é
  /// relido e as telas que mostram quem assina conferem de novo.
  final List<VoidCallback> aoMudarCertificados = [];

  /// Relê o certificado ativo. Devolve false (com o aviso na tela) quando não conseguiu ler; o
  /// certificado em uso fica o de antes.
  Future<bool> certificadosMudaram() async {
    final prest = prestador;
    final String novo;
    try {
      final lido = prest.isEmpty
          ? ''
          : agora<String>('cadastro.active_cert', {'prestador': prest});
      novo = lido is Future<String> ? await lido : lido;
    } catch (e) {
      registrar('Falha ao reler o certificado do prestador: $e', nivel: 'error');
      if (!encerrada) toast('Não foi possível conferir o certificado: $e', erro: true);
      return false;
    }
    // Trocou de prestador enquanto lia: a troca já releu o certificado do novo.
    if (encerrada || prestador != prest) return false;
    cert = novo;
    for (final f in List.of(aoMudarCertificados)) {
      f();
    }
    // Certificado novo pode ter tirado (ou posto) alguém do aviso de vencimento.
    agendar(const Duration(milliseconds: 400), () => unawaited(conferirCertificados()));
    return true;
  }

  // ---- certificados vencendo -------------------------------------------------------- //
  /// Antecedência do aviso de certificado vencendo, em dias.
  static const diasAvisoCertificado = 30;

  /// Certificados (próprios e de procuradores, de todos os prestadores que este usuário vê)
  /// que vencem em até [diasAvisoCertificado] dias ou já venceram, do mais urgente para o
  /// menos. A faixa da casca e a janela do aviso leem daqui.
  List<Map<String, dynamic>> certVencendo = const [];

  /// Redesenha só a faixa do aviso (a tela à vista fica como está).
  final ValueNotifier<int> tiqueCertificados = ValueNotifier(0);

  /// Certificados que o usuário dispensou nesta sessão (arquivo e validade): o aviso só volta
  /// quando entra um certificado que não está aqui. Renovar um deles não traz o aviso de volta.
  final Set<String> _certDispensados = {};

  static String _assinaturaCert(Map c) => '${c['cert_name']}|${c['not_after']}';

  bool get avisoCertificado =>
      certVencendo.any((c) => !_certDispensados.contains(_assinaturaCert(c)));

  void dispensarAvisoCertificado() {
    _certDispensados.addAll(certVencendo.map(_assinaturaCert));
    registrar('Aviso de certificado vencendo dispensado nesta sessão.');
    tiqueCertificados.value++;
  }

  bool _conferindoCertificados = false;
  bool _conferirCertificadosDeNovo = false;

  /// Relê os certificados vencendo (ao entrar, quando um certificado muda e de tempos em tempos).
  /// Um pedido durante a leitura faz outra leitura ao fim dela.
  Future<void> conferirCertificados() async {
    if (encerrada) return;
    if (_conferindoCertificados) {
      _conferirCertificadosDeNovo = true;
      return;
    }
    _conferindoCertificados = true;
    _conferirCertificadosDeNovo = false;
    try {
      final r = await chamar<List>('cadastro.certificados_vencendo', {
        'dias': diasAvisoCertificado,
      });
      if (encerrada) return;
      final novos = [for (final c in r) Map<String, dynamic>.from(c as Map)];
      if ('$novos' == '$certVencendo') return;
      certVencendo = novos;
      if (novos.isNotEmpty) {
        registrar('Certificados vencendo em até $diasAvisoCertificado dias: ${novos.length}.');
      }
      tiqueCertificados.value++;
    } catch (e) {
      registrar('Conferência dos certificados vencendo: $e', nivel: 'warning');
    } finally {
      _conferindoCertificados = false;
      if (_conferirCertificadosDeNovo && !encerrada) unawaited(conferirCertificados());
    }
  }

  /// Conferência da data e da hora (a faixa da casca e a confirmação da emissão leem daqui).
  late final Relogio relogio = Relogio(this);

  /// Abre as Configurações na aba do certificado (registrado pela tela de Configurações).
  VoidCallback? abrirCertificados;

  /// Abre as Configurações na aba Ambiente, a da numeração (registrado pela tela de
  /// Configurações).
  VoidCallback? abrirAmbiente;

  // ---- backup automático ------------------------------------------------------------ //
  /// Último clique, rolagem ou tecla no programa: o backup automático espera o programa parado.
  DateTime ultimaAtividade = DateTime.now();
  void marcarAtividade() => ultimaAtividade = DateTime.now();

  /// Quanto tempo sem uso antes de o backup automático começar.
  static const paradoParaBackup = Duration(minutes: 1);

  /// Sobe quando um backup automático começa ou termina (o cartão dele se redesenha).
  final ValueNotifier<int> tiqueBackupAutomatico = ValueNotifier(0);

  /// Faz o backup automático se ele venceu e o programa está parado. Com [agoraMesmo] (o botão
  /// "Fazer agora"), faz na hora. No Modo Cliente os bancos são do servidor: nada a fazer.
  /// Bancos ocupados por outra operação adiam o backup automático em silêncio (a próxima
  /// conferência tenta de novo).
  Future<void> backupAutomatico({bool agoraMesmo = false}) async {
    if (encerrada || Nucleo.modoCliente || backupEmAndamento) return;
    bool parado() =>
        trabalhos == 0 &&
        DateTime.now().difference(ultimaAtividade) >= paradoParaBackup;
    if (!agoraMesmo) {
      if (!parado()) return;
      try {
        final s = await chamar<Map>('backup.automatico_situacao');
        if (s['vencido'] != true) return;
      } catch (e) {
        registrar('Backup automático: situação ilegível: $e', nivel: 'warning');
        return;
      }
      if (encerrada || backupEmAndamento || !parado()) return;
    }
    backupEmAndamento = true;
    tiqueBackupAutomatico.value++;
    // O aviso só aparece quando o backup de fato começa (bancos ocupados não mostram nada).
    Aviso? h;
    void andamento(Object? aviso) {
      if (aviso is! Map || encerrada) return;
      final msg =
          'Backup automático: ${aviso['etapa']} — ${aviso['percentual']}%';
      final atual = h;
      if (atual == null) {
        h = toastProgresso(msg);
      } else {
        toastAndamento(atual, msg);
      }
    }

    void fim(String msg, {bool erro = false}) {
      final atual = h;
      if (atual == null) {
        toast(msg, erro: erro);
      } else {
        toastFim(atual, msg, erro: erro);
      }
    }

    await emSegundoPlano(() async {
      try {
        final r = await chamar<Map>('backup.automatico', {
          'agora_mesmo': agoraMesmo,
        }, andamento);
        if (r['feito'] == true) {
          final bytes = (r['bytes'] as num?) ?? 0;
          fim('Backup automático salvo (${tamanhoArquivo(bytes)}): ${r['arquivo']}');
        } else if (h case final atual?) {
          expirarAviso(atual);
        }
      } on ErroNucleo catch (e) {
        final ocupado = e.tipo == 'BackupOcupado' || e.tipo == 'BaseEmUso';
        if (ocupado && !agoraMesmo) {
          registrar('Backup automático adiado: $e');
          if (h case final atual?) expirarAviso(atual);
        } else if (ocupado) {
          // Nada foi tentado, e o cartão não guarda esta recusa: não manda o usuário para lá.
          fim('O backup automático não começou: $e', erro: true);
        } else {
          fim(
            'O backup automático falhou: $e Confira em Configurações › Geral › Backup.',
            erro: true,
          );
        }
      } catch (e) {
        fim('O backup automático falhou: $e', erro: true);
      } finally {
        backupEmAndamento = false;
        if (!encerrada) tiqueBackupAutomatico.value++;
      }
    });
  }

  /// Recarrega a página da Consulta (quando ela é a tela à vista).
  VoidCallback? recarregarConsulta;

  /// Uma nota nova entrou/mudou: Consulta e Cofre recarregam ao abrir.
  final List<VoidCallback> aoMudarNotas = [];
  void notasMudaram() {
    for (final f in List.of(aoMudarNotas)) {
      f();
    }
  }

  /// Os pagamentos do prestador mudaram em outro computador.
  final List<VoidCallback> aoMudarPagamentos = [];
  void pagamentosMudaram() {
    for (final f in List.of(aoMudarPagamentos)) {
      f();
    }
  }

  final Suspensa ddPrestador = Suspensa();
  bool ddPrestadorTravado = false;
  Uint8List? foto;

  // ---- redesenho --------------------------------------------------------------- //
  final ValueNotifier<int> tiqueCasca = ValueNotifier(0);
  final ValueNotifier<int> tiqueDialogos = ValueNotifier(0);
  final ValueNotifier<int> tiqueAvisos = ValueNotifier(0);
  final ValueNotifier<int> tiqueRegistros = ValueNotifier(0);

  /// Redesenha a casca (topo, faixa do ambiente, trilho) e a tela à vista. As telas
  /// guardadas só anotam que mudaram: são redesenhadas quando voltam a ser a da vez.
  /// O servidor recusou a emissão porque fixou o ambiente do prestador num ambiente diferente
  /// do desta tela: ela passa a mostrar o ambiente gravado. Devolve true quando era esse o erro.
  bool usarAmbienteDoServidor(Object erro, String prest) {
    if (erro is! ErroNucleo || erro.tipo != 'AmbienteAlterado') return false;
    final novo = erro.dados is Map ? (erro.dados as Map)['ambiente'] : null;
    if (novo is String && prest == prestador && novo != ambiente) {
      ambiente = novo;
      registrar('Ambiente do prestador fixado pelo servidor: $novo.');
      atualizar();
    }
    return true;
  }

  void atualizar() {
    if (encerrada) return;
    tiqueCasca.value++;
    for (final f in List.of(_ouvintesTela)) {
      f();
    }
  }

  final List<VoidCallback> _ouvintesTela = [];
  void aoAtualizar(VoidCallback f) => _ouvintesTela.add(f);
  void semAtualizar(VoidCallback f) => _ouvintesTela.remove(f);

  // ---- ganchos das telas ------------------------------------------------------- //
  /// Ao trocar de prestador: cada tela zera o que era do anterior.
  final List<VoidCallback> aoTrocarPrestador = [];

  /// Ao entrar numa tela (índice de navegação).
  final Map<int, VoidCallback> aoEntrar = {};

  /// Recarregam as listas que dependem dos cadastros (Emitir, Clientes, Consultar).
  final List<VoidCallback> recarregarTelas = [];

  /// Esc sem janela aberta: a tela à vista cancela a edição em curso (true = cancelou).
  final Map<int, bool Function()> escDaTela = {};

  /// Saiu das Configurações com um cartão em edição: volta tudo a travado.
  bool Function()? retravarConfig;

  /// Fila de contingência: para o ciclo de reenvio / refaz o aviso.
  VoidCallback? pararFila;
  VoidCallback? refazerAvisoFila;

  /// Cofre: sincronização em curso (manual ou automática) para de vez.
  final List<VoidCallback> aoPararTimers = [];

  final List<Timer> _timers = [];

  void _iniciar() {
    final permissoes = jaMapa('permissoes.carregar');
    final cores = jaMapa('aparencia.carregar');
    var lista = jaLista('cadastro.list_prestadores');
    final preferido = ja<String>('cadastro.ultimo_prestador', {
      'usuario_id': usuario.id,
    });
    List<String>? ordemInicial;
    if (!usuario.master) {
      final existentes = {for (final p in lista) p['documento'] as String};
      ordemInicial = [
        for (final d in ja<List>('usuarios.prestadores_permitidos', {
          'usuario': usuario.paraJson(),
        }))
          if (existentes.contains(d)) d as String,
      ];
      final permitidos = ordemInicial.toSet();
      lista = lista.where((p) => permitidos.contains(p['documento'])).toList();
    }
    _usarEntrada(permissoes, cores, lista, preferido, ordemInicial: ordemInicial);
    cert = prestador.isEmpty
        ? ''
        : ja<String>('cadastro.active_cert', {'prestador': prestador});
    ambiente = prestador.isEmpty
        ? ambProducao
        : ja<String>('cadastro.get_ambiente', {'prestador': prestador});
    _carregarPreferenciasDoPrestador();
    unawaited(carregarFoto());
    HardwareKeyboard.instance.addHandler(_tecla);
  }

  void _usarEntrada(
    Map<String, dynamic> permissoes,
    Map<String, dynamic> cores,
    List<Map<String, dynamic>> lista,
    String preferido, {
    List<String>? ordemInicial,
  }) {
    // Arquivo grande escolhido: não há teto, mas quem escolheu fica sabendo que pode demorar. Aqui, e
    // não em _iniciar, porque o Modo Cliente e o navegador entram por conectar().
    aoEscolherArquivoGrande = (nome, tamanho) => toastAviso(
      'Arquivo grande: $nome tem ${tamanhoArquivo(tamanho)}. '
      '${kIsWeb || Nucleo.modoCliente ? 'O envio ao servidor pode levar alguns minutos.' : 'A leitura pode levar alguns instantes.'}',
    );
    Permissoes.carregar(permissoes);
    aparenciaAtual = Aparencia(cores['fundo'] as String, cores['cartoes'] as String);
    _lerTarjaProducao();
    prestador = ja<String>('cadastro.escolher_prestador_inicial', {
      'disponiveis': ordemInicial ?? [for (final p in lista) p['documento']],
      'preferido': preferido,
    });
    semPrestador = !usuario.master && lista.isEmpty;
    ddPrestadorTravado = lista.isEmpty || (!usuario.master && lista.length == 1);
    ddPrestador.opcoes = [
      for (final p in lista)
        Opcao(p['documento'] as String, p['display'] as String),
    ];
    ddPrestador.por(prestador);
    if (prestador.isEmpty) navAtual = 3;
  }

  void _carregarPreferenciasDoPrestador() {
    try {
      pdfNativo =
          Preferencias.lerJa('ui.pdf_nativo', prestador: prestador) != '0';
    } catch (_) {
      pdfNativo = true;
    }
    try {
      minimizarAoFechar =
          Preferencias.lerJa(metaMinimizarAoFechar, prestador: prestador) ==
          '1';
    } catch (_) {
      minimizarAoFechar = false;
    }
  }

  /// Pedidos de [recarregarPrestadores]: vale só a resposta do mais recente.
  int _leituraPrestadores = 0;

  /// Refaz a lista de prestadores do seletor. Devolve false (com o aviso na tela) quando não
  /// conseguiu ler; a lista fica a de antes.
  Future<bool> recarregarPrestadores() async {
    final leitura = ++_leituraPrestadores;
    List<Map<String, dynamic>> lista;
    try {
      final juntas = agoraJuntas([
        agoraLista('cadastro.list_prestadores'),
        if (!usuario.master)
          agora<List>('usuarios.prestadores_permitidos', {
            'usuario': usuario.paraJson(),
          }),
      ]);
      final lidas = juntas is List<Object?> ? juntas : await juntas;
      lista = lidas[0] as List<Map<String, dynamic>>;
      if (!usuario.master) {
        final permitidos = (lidas[1] as List).cast<String>().toSet();
        lista = [
          for (final p in lista)
            if (permitidos.contains(p['documento'])) p,
        ];
      }
    } catch (e) {
      registrar('Falha ao reler a lista de prestadores: $e', nivel: 'error');
      if (!encerrada) toast('Não foi possível atualizar a lista de prestadores: $e', erro: true);
      return false;
    }
    if (encerrada || leitura != _leituraPrestadores) return false;
    ddPrestadorTravado = lista.isEmpty || (!usuario.master && lista.length == 1);
    ddPrestador.opcoes = [
      for (final p in lista)
        Opcao(p['documento'] as String, p['display'] as String),
    ];
    ddPrestador.avisar();
    tiqueCasca.value++;
    return true;
  }

  Future<void> carregarFoto() async {
    try {
      // Pronta (modo normal): a foto entra no mesmo passo, sem um quadro sem ela.
      final lida = agora<String?>('usuarios.get_foto', {'usuario_id': usuario.id});
      _usarFoto(lida is Future<String?> ? await lida : lida);
    } catch (_) {
      foto = null;
    }
  }

  void _usarFoto(String? fotoBase64) {
    try {
      foto = (fotoBase64 == null || fotoBase64.isEmpty) ? null : base64Decode(fotoBase64);
    } on FormatException {
      foto = null;
    }
  }

  // ---- permissões -------------------------------------------------------------- //
  int get nivel => usuario.nivel;
  bool get master => usuario.master;
  bool pode(int n) => nivel >= n;
  final _autorizacoes = <String, (Usuario, int, DateTime)>{};

  void limparAutorizacoes() => _autorizacoes.clear();

  bool temPermissao(String chave, {bool somenteLogado = false}) =>
      somenteLogado ? pode(Permissoes.efetivo(chave)) : autorizadorDaAcao(chave) != null;

  Usuario? autorizadorDaAcao(String chave) {
    final n = Permissoes.efetivo(chave);
    if (chave != 'config.senha_mestra' && pode(n)) return usuario;
    if (chave == 'usuarios.permissoes') return null;
    final agora = DateTime.now();
    for (final entrada in _autorizacoes.entries.toList().reversed) {
      final (autorizador, nivel, ate) = entrada.value;
      final cobre = entrada.key == chave ||
          (chave != 'config.senha_mestra' && chave.startsWith('${entrada.key}.'));
      if (cobre && nivel >= n && agora.isBefore(ate)) return autorizador;
    }
    return null;
  }

  Future<bool> autorizarAcao(String chave) {
    final resultado = Completer<bool>();
    exigirPermissao(
      chave,
      () => resultado.complete(true),
      aoCancelar: () => resultado.complete(false),
    );
    return resultado.future;
  }

  /// Em vez de BLOQUEAR uma ação restrita, pede a SENHA de um usuário com nível suficiente.
  /// Se o operador logado já tem o nível, libera direto.
  void exigirPermissao(
    String chave,
    VoidCallback aoOk, {
    String? titulo,
    VoidCallback? aoCancelar,
    bool semprePedirSenha = false,
  }) {
    titulo ??= Permissoes.regras.firstWhere((r) => r.id == chave).titulo;
    final n = Permissoes.efetivo(chave);
    if (temPermissao(chave) && !semprePedirSenha) {
      aoOk();
      return;
    }
    late final Dialogo d;
    var erro = '';
    var processando = false;
    var concedida = false;
    // Código de autorização (2 caracteres) seguido da senha, num campo só.
    late final TextEditingController credencial;
    late final FocusNode focoCredencial;
    const prazo = Duration(seconds: 8);
    String? proposta;

    void descartarProposta() {
      final token = proposta;
      proposta = null;
      if (token != null) {
        unawaited(chamar<Object?>(
          'permissoes.cancelar_autorizacao',
          {'token': token},
        ).catchError((Object _) => null));
      }
    }

    Future<void> ok() async {
      if (processando) return;
      if (credencial.text.length <= tamanhoCodigo) {
        erro = 'Digite o código de autorização seguido da senha.';
        d.atualizar();
        return;
      }
      processando = true;
      erro = '';
      d.atualizar();
      final tempo = Stopwatch()..start();
      try {
        final token = await chamar<String?>('permissoes.preparar_autorizacao', {
          'chave': chave,
          'credencial': credencial.text,
        }).timeout(prazo);
        proposta = token;
        if (!viva || !d.aberto) return;
        if (token == null) {
          erro = 'Confira o código, a senha e o nível de quem vai autorizar.';
          credencial.clear();
          focar(focoCredencial);
          return;
        }
        final restante = prazo - tempo.elapsed;
        if (restante <= Duration.zero) throw TimeoutException('Autorização');
        final r = await chamar<Map>('permissoes.confirmar_autorizacao', {
          'token': token,
        }).timeout(restante);
        if (!viva || !d.aberto) return;
        final u = Usuario.deJson(Map<String, dynamic>.from(r['usuario'] as Map));
        final duracao = Duration(seconds: r['duracao'] as int);
        _autorizacoes.remove(chave);
        _autorizacoes[chave] = (u, r['nivel'] as int, DateTime.now().add(duracao));
        proposta = null;
        concedida = true;
        fecharEsta(d);
        agendar(duracao, atualizar);
      } on TimeoutException {
        erro = 'O serviço demorou para responder. Tente autorizar de novo.';
      } catch (e) {
        erro = '$e';
      } finally {
        descartarProposta();
        if (viva && d.aberto) {
          processando = false;
          d.atualizar();
        }
      }
      if (concedida && viva) aoOk();
    }

    void cancelar() {
      registrar('Autorização de nível $n cancelada ($titulo)');
      fecharEsta(d);
    }

    d = Dialogo(
      titulo: (_) => textoTitulo(
        'Autorização',
        peso: FontWeight.bold,
        cor: Colors.indigo.shade700,
      ),
      largura: 420,
      conteudo: (_) => col(
        [
          Tx(
            'Senha de nível $n',
            cor: corDoNivel(n),
            peso: FontWeight.bold,
            tam: Letra.texto,
            largura: TamanhosDialogos.rotuloSenhaDeNivelN.largura,
            altura: TamanhosDialogos.rotuloSenhaDeNivelN.altura,
            idLayout: 'TamanhosDialogos.rotuloSenhaDeNivelN',
          ),
          CampoTexto(
            controle: credencial,
            largura: TamanhosDialogos.campoSenha.largura,
            senha: true,
            revelarSenha: true,
            focoInicial: true,
            desabilitado: processando,
            foco: focoCredencial,
            aoEnviar: (_) => ok(),
            altura: TamanhosDialogos.campoSenha.altura,
            idLayout: 'TamanhosDialogos.campoSenha',
          ),
          Tx(
            'Digite o código de autorização seguido da senha',
            cor: Colors.grey.shade700,
            tam: Letra.apoio,
            largura: TamanhosDialogos.rotuloDicaCodigo.largura,
            altura: TamanhosDialogos.rotuloDicaCodigo.altura,
            idLayout: 'TamanhosDialogos.rotuloDicaCodigo',
          ),
          Tx(
            processando ? 'Conferindo autorização…' : erro,
            cor: processando ? null : Colors.red.shade600,
            tam: Letra.apoio,
            largura: TamanhosDialogos.rotuloErro.largura,
            altura: TamanhosDialogos.rotuloErro.altura,
            idLayout: 'TamanhosDialogos.rotuloErro',
          ),
        ],
        justa: true,
        espaco: 8,
        idLayout: 'Grupo.app.col.1',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: cancelar,
          largura: TamanhosDialogos.botaoCancelar.largura,
          altura: TamanhosDialogos.botaoCancelar.altura,
          idLayout: 'TamanhosDialogos.botaoCancelar',
        ),
        Botao(
          'OK',
          aoClicar: processando ? null : ok,
          largura: TamanhosDialogos.botaoOK.largura,
          altura: TamanhosDialogos.botaoOK.altura,
          idLayout: 'TamanhosDialogos.botaoOK',
        ),
      ],
      // Esc/"X" fecham sem passar por `cancelar`: quem depende do aoCancelar para
      // destravar estado (a trava do botão Emitir) não pode ficar preso.
      aoFechar: () {
        if (!concedida) {
          descartarProposta();
          aoCancelar?.call();
        }
      },
      idLayout: 'Janela.app.Dialogo.1',
    );
    credencial = d.texto();
    focoCredencial = d.foco();
    mostrarDialogo(d);
  }

  // ---- janelas ----------------------------------------------------------------- //
  final List<Dialogo> dialogos = [];

  /// Aviso de reconexão do Modo Cliente: Esc não fecha, some sozinho quando a conexão volta.
  static const marcadorReconexao = 'reconexao';

  /// Marcadores de janela que só podem existir UMA vez na pilha.
  static const _unicos = {
    'confirmar_emissao',
    '_modal_obrigatorio_',
    'novo_usuario',
    marcadorReconexao,
  };

  void mostrarDialogo(Dialogo d) {
    final m = d.marcador;
    if (m != null &&
        _unicos.contains(m) &&
        dialogos.any((x) => x.marcador == m)) {
      return;
    }
    d.aberto = true;
    dialogos.add(d);
    tiqueDialogos.value++;
    Trilha.agendar();
  }

  /// Fecha a janela do TOPO.
  void fecharDialogo() {
    if (dialogos.isEmpty) return;
    final d = dialogos.removeLast();
    tiqueDialogos.value++;
    _aoFechou(d);
    Trilha.agendar();
  }

  /// Fecha UMA janela específica, esteja ela no topo ou não.
  void fecharEsta(Dialogo d) {
    if (!dialogos.remove(d)) return;
    tiqueDialogos.value++;
    _aoFechou(d);
    Trilha.agendar();
  }

  bool dialogoAberto(Dialogo? d) => d != null && dialogos.contains(d);

  void _aoFechou(Dialogo d) {
    final cb = d.aoFechar;
    d.aoFechar = null;
    d.descartar();
    if (cb == null) return;
    try {
      cb();
    } catch (e) {
      registrar('Falha no gancho de fechamento do diálogo: $e', nivel: 'error');
    }
  }

  bool get decisaoObrigatoria =>
      dialogos.any((d) => d.marcador == '_modal_obrigatorio_');

  bool _escCancelouEdicao() {
    try {
      if (dialogos.isNotEmpty) {
        final gancho = dialogos.last.escCancelaEdicao;
        return gancho != null ? gancho() : false;
      }
      if (navAtual == 3) return retravarConfig?.call() ?? false;
      return escDaTela[navAtual]?.call() ?? false;
    } catch (e) {
      registrar('Falha ao cancelar a edição pelo Esc: $e', nivel: 'error');
    }
    return false;
  }

  bool _tecla(KeyEvent e) {
    if (editorLayoutAtivo) return false;
    if (encerrada || e is! KeyDownEvent) return false;
    if (e.logicalKey == LogicalKeyboardKey.escape) {
      // Decisão OBRIGATÓRIA (falha de transmissão com a DPS já assinada) e aviso de
      // reconexão: Esc não fecha.
      if (dialogos.isNotEmpty &&
          (dialogos.last.marcador == '_modal_obrigatorio_' ||
              dialogos.last.marcador == marcadorReconexao)) {
        return false;
      }
      // Menu aberto por cima (lista suspensa, ⋮): ele se fecha com este Esc, e só ele.
      if (menusAbertos.isNotEmpty) return false;
      if (_escCancelouEdicao()) return false;
      fecharDialogo();
    } else if ((e.logicalKey == LogicalKeyboardKey.enter ||
            e.logicalKey == LogicalKeyboardKey.numpadEnter) &&
        dialogos.isNotEmpty) {
      if (dialogos.last.marcador == '_enter_fecha_') fecharDialogo();
    }
    return false;
  }

  /// Título de janela com "X" no canto direito (Esc também fecha).
  LinhaTitulo tituloComX(Object titulo, {bool desabilitado = false}) {
    final cabecalho = titulo is Widget ? titulo : textoTitulo(titulo as String);
    return LinhaTitulo([
      Expanded(child: cabecalho),
      BotaoIcone(
        Icons.close,
        dica: 'Fechar (Esc)',
        aoClicar: fecharDialogo,
        desabilitado: desabilitado,
        largura: TamanhosDialogos.botaoFecharEsc.largura,
        altura: TamanhosDialogos.botaoFecharEsc.altura,
        idLayout: 'TamanhosDialogos.botaoFecharEsc',
      ),
    ]);
  }

  /// Devolve o foco a um campo (depois do quadro em curso).
  void focar(FocusNode? foco) {
    if (foco == null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      try {
        if (foco.canRequestFocus) foco.requestFocus();
      } catch (_) {}
    });
    WidgetsBinding.instance.scheduleFrame();
  }

  // ---- avisos do rodapé -------------------------------------------------------- //
  static const duracaoAviso = Duration(seconds: 3);
  static const duracaoAvisoErro = Duration(seconds: 5);

  final List<Aviso> avisos = [];

  void _redesenharAvisos() {
    if (encerrada) return;
    tiqueAvisos.value++;
    // Um aviso costuma acompanhar uma mudança na tela.
    Trilha.agendar();
  }

  void expirarAviso(Aviso a) {
    if (avisos.remove(a)) _redesenharAvisos();
  }

  void _agendarSumico(Aviso a, bool erro) {
    agendar(erro ? duracaoAvisoErro : duracaoAviso, () => expirarAviso(a));
  }

  /// Aviso informativo: empilha sobre os existentes e some sozinho.
  void toast(String msg, {bool erro = false}) {
    if (encerrada) return;
    final a = Aviso(msg, erro: erro);
    avisos.add(a);
    _redesenharAvisos();
    _agendarSumico(a, erro);
    _registroNovo(msg, erro);
  }

  /// Aviso que pede atenção (amarelo), sem ser erro.
  void toastAviso(String msg) {
    if (encerrada) return;
    final a = Aviso(msg)..aviso = true;
    avisos.add(a);
    _redesenharAvisos();
    _agendarSumico(a, false);
    _registroNovo(msg, false);
  }

  /// Aviso de PROGRESSO (anel girando): fica até [toastFim].
  Aviso toastProgresso(String msg) {
    final a = Aviso(msg, progresso: true);
    avisos.add(a);
    _redesenharAvisos();
    a.registro = _registroNovo(msg, false, progresso: true);
    return a;
  }

  /// Converte um aviso de progresso no resultado e agenda o sumiço.
  bool backupEmAndamento = false;

  void toastAndamento(Aviso a, String msg) {
    if (encerrada) return;
    a.msg = msg;
    _redesenharAvisos();
    final r = a.registro;
    if (r != null) {
      r.msg = msg;
      r.ts = DateTime.now();
      _registrosMudaram();
    }
  }

  void toastFim(Aviso a, String msg, {bool erro = false, bool aviso = false}) {
    if (encerrada) return;
    if (!avisos.contains(a)) avisos.add(a);
    a
      ..msg = msg
      ..erro = erro
      ..aviso = aviso && !erro
      ..progresso = false
      ..feito = true;
    _redesenharAvisos();
    _agendarSumico(a, erro);
    final r = a.registro;
    if (r != null) {
      _registroMudou(r, msg, erro);
      r.aviso = a.aviso;
    } else {
      _registroNovo(msg, erro).aviso = a.aviso;
    }
  }

  // ---- registros da sessão ------------------------------------------------------ //
  static const maxRegistros = 100;
  final List<Registro> registros = [];
  int naoLidos = 0;
  Dialogo? dialogoRegistros;

  bool get _registrosAbertos => dialogoAberto(dialogoRegistros);

  Registro _registroNovo(String msg, bool erro, {bool progresso = false}) {
    final r = Registro(msg, erro, progresso, _registrosAbertos);
    if (!progresso) _gravarRegistro(msg, erro);
    registros.add(r);
    while (registros.length > maxRegistros) {
      final antigo = registros.indexWhere((r) => !r.progresso);
      if (antigo < 0) break;
      registros.removeAt(antigo);
    }
    _registrosMudaram();
    return r;
  }

  void _registroMudou(Registro r, String msg, bool erro) {
    r
      ..msg = msg
      ..erro = erro
      ..progresso = false
      ..ts = DateTime.now();
    _gravarRegistro(msg, erro);
    if (!_registrosAbertos) r.lido = false;
    _registrosMudaram();
  }

  /// Todo registro da sessão vai também para o registro em disco (é de lá que o
  /// "Consultar" lê). Processo em andamento grava só o desfecho.
  void _gravarRegistro(String msg, bool erro) {
    registrar(
      msg.split(RegExp(r'\s+')).where((p) => p.isNotEmpty).join(' '),
      nivel: erro ? 'error' : 'info',
      nome: 'registro',
    );
  }

  void _registrosMudaram() {
    naoLidos = registros.where((r) => !r.lido).length;
    if (!encerrada) tiqueRegistros.value++;
  }

  void marcarRegistrosLidos() {
    for (final r in registros) {
      r.lido = true;
    }
    naoLidos = 0;
    tiqueRegistros.value++;
  }

  // ---- tempo e trabalho em segundo plano ---------------------------------------- //
  bool get viva => !encerrada;

  Timer agendar(Duration espera, VoidCallback fn) {
    late final Timer t;
    t = Timer(espera, () {
      _timers.remove(t);
      if (viva) fn();
    });
    _timers.add(t);
    return t;
  }

  /// Conta o trabalho enquanto ele corre: fechar a janela e sair esperam por ele.
  Future<void> emSegundoPlano(Future<void> Function() fn) async {
    trabalhos++;
    try {
      await fn();
    } catch (e, pilha) {
      registrar(
        'Erro no trabalho em segundo plano: $e\n$pilha',
        nivel: 'error',
        nome: 'app',
      );
    } finally {
      trabalhos--;
    }
  }

  int lotesPendentes = 0;
  Future<void> atualizarLotesPendentes() async {
    final p = prestador;
    if (p.isEmpty || !temPermissao('lotes')) {
      lotesPendentes = 0;
      return;
    }
    try {
      final lista = await chamar<List>('lotes.execucoes', {'prestador': p});
      if (!viva || prestador != p) return;
      lotesPendentes = lista.where((e) => (e['pendentes'] as int) > 0).length;
      tiqueCasca.value++;
    } catch (e) {
      debugPrint('Não foi possível atualizar pendências dos lotes: $e');
    }
  }

  final _janelasLendo = <String>{};

  /// Lê o que uma janela precisa antes de abri-la. No Modo Cliente a leitura atravessa a
  /// rede: um segundo clique enquanto ela corre é ignorado, e o erro vira aviso. Devolve
  /// null quando não deve abrir (erro, leitura em andamento ou programa fechando).
  Future<(T,)?> lerParaAbrir<T>(String janela, FutureOr<T> Function() ler) async {
    if (!_janelasLendo.add(janela)) return null;
    try {
      // Pronto (modo normal): a janela abre no mesmo passo do clique, sem esperar.
      final lido = ler();
      final valor = lido is Future<T> ? await lido : lido;
      return viva ? (valor,) : null;
    } catch (e) {
      if (viva) toast('Não foi possível abrir $janela: $e', erro: true);
      return null;
    } finally {
      _janelasLendo.remove(janela);
    }
  }

  bool get ocupado => trabalhos > 0 || decisaoObrigatoria;

  void pararTimers({bool encerrarRede = true}) {
    pararFila?.call();
    if (encerrarRede) {
      // Sem esperar: no Modo Cliente o pedido atravessa a rede e a saída não fica presa nele.
      try {
        final r = agora<Object?>('correio.encerrar_smtp');
        if (r is Future<Object?>) unawaited(r.then((_) {}, onError: (_) {}));
      } catch (_) {}
    }
    for (final f in List.of(aoPararTimers)) {
      try {
        f();
      } catch (_) {}
    }
    for (final t in List.of(_timers)) {
      t.cancel();
    }
    _timers.clear();
  }

  bool _saindo = false;
  /// [forcar]: o "Sair" do aviso de reconexão, com operações ainda à espera da conexão (elas
  /// terminam com o aviso de conexão encerrada).
  Future<void> sair({bool forcar = false}) async {
    if (_saindo) return;
    if (ocupado && !forcar) {
      toast(
        'Conclua a operação ou a decisão de transmissão pendente antes de sair.',
        erro: true,
      );
      return;
    }
    _saindo = true;
    trabalhos++;
    pararTimers(encerrarRede: false);
    try {
      // O que a tela mostrou até aqui vai para o log antes de a sessão acabar.
      await Trilha.esvaziar().timeout(
        const Duration(seconds: 1),
        onTimeout: () {},
      );
      if (sairDoServidor case final sairRemoto?) {
        await sairRemoto();
        encerrar();
        aoSair();
        return;
      }
      try {
        await _registrosPendentes.timeout(const Duration(seconds: 1));
        await chamar<Object?>('registro.registrar', {
          'nome': 'gui',
          'nivel': 'info',
          'msg': 'Logout do usuário ${usuario.login}',
        }).timeout(const Duration(seconds: 1));
        await chamar<Object?>('correio.encerrar_smtp', {
          'aguardar': false,
        }).timeout(const Duration(seconds: 1));
      } catch (e) {
        debugPrint('Falha na preparação do logout: $e');
      }
      await chamar<Object?>(
        'banco.trancar',
      ).timeout(const Duration(seconds: 3));
      encerrar();
      aoSair();
    } catch (e) {
      // O serviço pode estar sem resposta: este aviso não faz outra chamada síncrona a ele.
      debugPrint('Falha ao concluir logout: $e');
      final aviso = Aviso(
        'Não foi possível concluir a saída do usuário. Tente novamente ou feche o programa.',
        erro: true,
      );
      avisos.add(aviso);
      _redesenharAvisos();
      _agendarSumico(aviso, true);
    } finally {
      trabalhos--;
      _saindo = false;
    }
  }

  /// Arrumação de quem vai fechar o processo: o SMTP é solto, o dados.key sai igual à cópia
  /// guardada dentro do banco e o registro vai para o disco. Roda uma vez só.
  static bool _arrumado = false;
  static Future<void> arrumarParaFechar() async {
    if (_arrumado) {
      try {
        await chamar<Object?>('registro.sincronizar');
      } catch (_) {}
      return;
    }
    _arrumado = true;
    try {
      await Trilha.esvaziar().timeout(
        const Duration(seconds: 1),
        onTimeout: () {},
      );
    } catch (_) {}
    try {
      await _registrosPendentes;
    } catch (_) {}
    try {
      await chamar<Object?>('correio.encerrar_smtp', {'aguardar': false});
    } catch (_) {}
    try {
      if (await chamar<bool>('banco.destrancado')) {
        await chamar<Object?>('chaves.conferir', {'motivo': 'fechamento'});
      }
    } catch (e) {
      debugPrint('Falha ao conferir o dados.key no fechamento: $e');
    }
    try {
      await chamar<Object?>('registro.registrar', {
        'nome': 'app',
        'nivel': 'info',
        'msg': 'Aplicativo encerrando.',
      });
    } catch (_) {}
    try {
      await chamar<Object?>('registro.sincronizar');
    } catch (_) {}
  }

  /// Fecha o programa — e o reabre, se [reabrir] (depois de restaurar um backup: o que está
  /// em memória é dos bancos antigos). Recusa enquanto houver trabalho em segundo plano ou
  /// uma decisão de transmissão pendente. Devolve false se recusou.
  Future<bool> fechar({bool reabrir = false}) async {
    if (ocupado) {
      toast(
        'Conclua a operação ou a decisão de transmissão pendente antes de fechar.',
        erro: true,
      );
      return false;
    }
    if (_fechando) return false;
    _fechando = true;
    pararTimers(encerrarRede: false);
    await arrumarParaFechar().timeout(
      const Duration(seconds: 2),
      onTimeout: () {},
    );
    if (reabrir) {
      // Só depois da arrumação: este processo já não segura o banco nem o registro.
      try {
        await Process.start(
          Platform.resolvedExecutable,
          const [],
          mode: ProcessStartMode.detached,
          // A cópia nova espera esta fechar (um aberto por computador).
          environment: const {'NFSE_REABRIR': '1'},
        );
      } catch (e) {
        registrar(
          'Nao foi possivel reabrir o aplicativo: $e',
          nivel: 'error',
          nome: 'app',
        );
      }
    }
    await encerrarProcesso();
    return true;
  }

  bool _fechando = false;

  void encerrar() {
    if (encerrada) return;
    encerrada = true;
    final eventos = _eventosServidor;
    if (eventos != null) unawaited(eventos.cancel());
    _avisoReconexao?.descartar();
    _avisoReconexao = null;
    limparAutorizacoes();
    HardwareKeyboard.instance.removeHandler(_tecla);
    for (final t in List.of(_timers)) {
      t.cancel();
    }
    _timers.clear();
    for (final d in List.of(dialogos)) {
      d.descartar();
    }
    dialogos.clear();
  }

  // ---- navegação ---------------------------------------------------------------- //
  /// Telas (índice de navegação): 0 Emitir, 1 Clientes, 2 Consultar, 3 Configurações,
  /// 4 Cofre, 5 Lotes, 6 Dashboard, 7 Pagamentos. Configurações fica no rodapé do trilho.
  static List<int> get trilhoNav => [
    navDashboard,
    0,
    5,
    1,
    2,
    4,
    if (pagamentosDisponiveis) navPagamentos,
  ];
  static const navDashboard = 6;
  static const navPagamentos = 7;

  /// Pagamentos (contas a receber) e os campos da Emitir que vieram com ele (Data de emissão, Vencimento
  /// original e Vincular pagamento). No Modo Cliente e no navegador, só com um Baiacu Server que os tenha
  /// (depois da 1.1.1.2): é ele que confere e grava.
  static bool get pagamentosDisponiveis =>
      !Nucleo.modoCliente || Nucleo.recursosServidor.contains('pagamentos');
  static const modulosNavegacao = [
    'emitir',
    'clientes',
    'consultar',
    'config',
    'cofre',
    'lotes',
    'dashboard',
    'pagamentos',
  ];
  static Map<int, int> get navTrilho => {
    for (final (i, n) in trilhoNav.indexed) n: i,
  };

  /// Nome de cada tela (índice de navegação) como aparece no log.
  static const nomesTelas = [
    'Emitir',
    'Clientes',
    'Consultar',
    'Configurações',
    'Cofre',
    'Emitir em Lote',
    'Dashboard',
    'Pagamentos',
  ];

  void irPara(int indice) {
    final chave = modulosNavegacao[indice];
    if (!temPermissao(chave)) {
      exigirPermissao(chave, () => irPara(indice));
      return;
    }
    final anterior = navAtual;
    if (anterior == 3 && indice != 3) retravarConfig?.call();
    navAtual = indice;
    // A dica aberta na tela que sai some com uma animação, e a tela guardada fica com as
    // animações paradas (TickerMode): a dica ficava presa por cima da tela nova. Ela some agora,
    // e a tela que sai segue com as animações ligadas até a dica terminar de sumir de fato
    // (75 ms; um prazo fixo não bastava quando a tela nova demorava a montar).
    if (anterior != indice && Tooltip.dismissAllToolTips()) {
      navSaindo = anterior;
      _esperarDicaSumir(0);
    }
    Trilha.tela = nomesTelas[indice];
    aoEntrar[indice]?.call();
    atualizar();
  }

  /// Confere de 100 em 100 ms (até 3 s) se a dica da tela que saiu já sumiu. Enquanto ela
  /// some, `dismissAllToolTips` responde `true` e não faz mais nada.
  void _esperarDicaSumir(int vez) {
    _saida?.cancel();
    _saida = Timer(const Duration(milliseconds: 100), () {
      if (encerrada) return;
      if (vez < 30 && Tooltip.dismissAllToolTips()) {
        _esperarDicaSumir(vez + 1);
        return;
      }
      navSaindo = null;
      tiqueCasca.value++;
    });
  }

  // ---- prestador ----------------------------------------------------------------- //
  void aoEscolherPrestador(String? escolha) {
    final novo = escolha ?? '';
    if (novo.isEmpty || novo == prestador) return;
    // Confirmação antes de trocar. A lista é REVERTIDA já — Esc/Cancelar deixam tudo
    // consistente; só o Confirmar efetiva a troca.
    final antigo = prestador;
    final rotulo =
        ddPrestador.opcoes
            .where((o) => o.chave == novo)
            .map((o) => o.texto)
            .firstOrNull ??
        formatarDocumento(novo);
    ddPrestador.por(antigo);
    ddPrestador.avisar();
    mostrarDialogo(
      Dialogo(
        titulo: (_) => textoTitulo('Trocar de prestador'),
        largura: 440,
        conteudo: (_) => col(
          [
            Tx(
              'Trocar o prestador ativo para:\n$rotulo?',
              largura: TamanhosDialogos
                  .rotuloTrocarOPrestadorAtivoParaNRotulo
                  .largura,
              altura: TamanhosDialogos
                  .rotuloTrocarOPrestadorAtivoParaNRotulo
                  .altura,
              idLayout:
                  'TamanhosDialogos.rotuloTrocarOPrestadorAtivoParaNRotulo',
            ),
            Tx(
              'As telas (emissão, clientes, consultas) passam a mostrar os dados '
              'do prestador escolhido.',
              tam: Letra.apoio,
              cor: Colors.grey.shade700,
              largura: TamanhosDialogos
                  .rotuloAsTelasEmissaoClientesConsultasPassamAMostrar
                  .largura,
              altura: TamanhosDialogos
                  .rotuloAsTelasEmissaoClientesConsultasPassamAMostrar
                  .altura,
              idLayout:
                  'TamanhosDialogos.rotuloAsTelasEmissaoClientesConsultasPassamAMostrar',
            ),
          ],
          justa: true,
          espaco: 8,
          idLayout: 'Grupo.app.col.2',
        ),
        acoes: (_) => [
          Botao.texto(
            'Cancelar',
            aoClicar: fecharDialogo,
            largura: TamanhosDialogos.botaoCancelar2.largura,
            altura: TamanhosDialogos.botaoCancelar2.altura,
            idLayout: 'TamanhosDialogos.botaoCancelar2',
          ),
          Botao(
            'Trocar',
            icone: Icons.swap_horiz,
            aoClicar: () {
              fecharDialogo();
              ddPrestador.por(novo);
              unawaited(trocarPrestador(novo));
            },
            largura: TamanhosDialogos.botaoTrocar.largura,
            altura: TamanhosDialogos.botaoTrocar.altura,
            idLayout: 'TamanhosDialogos.botaoTrocar',
          ),
        ],
        idLayout: 'Janela.app.Dialogo.2',
      ),
    );
  }

  /// Trocas de prestador pedidas: vale só a mais recente (duas trocas seguidas no Modo Cliente
  /// podem ter as respostas do servidor fora de ordem).
  int _trocaPrestador = 0;

  /// Troca o prestador em uso. O certificado e o ambiente do novo são lidos antes de a tela
  /// mudar; se a leitura falha, o prestador continua o de antes (com o aviso). Devolve true
  /// quando a troca valeu.
  Future<bool> trocarPrestador(String documento) async {
    final troca = ++_trocaPrestador;
    final novo = documento;
    if (novo.isNotEmpty && novo != prestador) {
      registrar('Prestador selecionado: ${formatarDocumento(novo)}');
    }
    var novoCert = '';
    var novoAmbiente = ambProducao;
    if (novo.isNotEmpty) {
      // No modo normal as três respondem na hora e a troca acontece no mesmo passo do clique,
      // sem espera; no Modo Cliente vão juntas ao servidor.
      // Lembrar o último prestador não impede a troca: a falha só vira aviso.
      void falhaGuardar(Object e) {
        registrar(
          'Falha ao guardar o último prestador selecionado: $e',
          nivel: 'error',
        );
        if (!encerrada) toast('Não foi possível lembrar o prestador selecionado.', erro: true);
      }

      try {
        final guardado = agora<Object?>('cadastro.guardar_ultimo_prestador', {
          'usuario_id': usuario.id,
          'documento': novo,
        });
        if (guardado is Future<Object?>) {
          unawaited(guardado.then<void>((_) {}, onError: falhaGuardar));
        }
      } catch (e) {
        falhaGuardar(e);
      }
      try {
        final juntas = agoraJuntas([
          agora<String>('cadastro.active_cert', {'prestador': novo}),
          agora<String>('cadastro.get_ambiente', {'prestador': novo}),
        ]);
        final lidas = juntas is List<Object?> ? juntas : await juntas;
        novoCert = lidas[0] as String;
        novoAmbiente = ambienteDoCliente(novo, lidas[1] as String);
      } catch (e) {
        registrar(
          'Falha ao trocar para o prestador ${formatarDocumento(novo)}: $e',
          nivel: 'error',
        );
        if (troca == _trocaPrestador && !encerrada) {
          ddPrestador.por(prestador);
          ddPrestador.avisar();
          toast('Não foi possível trocar de prestador: $e', erro: true);
        }
        return false;
      }
    }
    if (troca != _trocaPrestador || encerrada) return false;
    prestador = novo;
    _carregarPreferenciasDoPrestador();
    semPrestador = novo.isEmpty && !usuario.master;
    cert = novoCert;
    ambiente = novoAmbiente;
    lotesPendentes = 0;
    unawaited(atualizarLotesPendentes());
    // Zera TODO estado preso ao prestador anterior.
    emailCfg = null; // config de e-mail é POR prestador
    for (final f in List.of(aoTrocarPrestador)) {
      f();
    }
    ddPrestador.por(prestador);
    ddPrestador.avisar();
    // Fila de contingência é POR prestador: reinicia o ciclo/aviso para o novo.
    pararFila?.call();
    refazerAvisoFila?.call();
    for (final f in List.of(recarregarTelas)) {
      f();
    }
    // Re-renderiza a ABA ATUAL já com os dados do novo prestador (ficou sem prestador: vai
    // para as Configurações, a única tela que funciona assim).
    irPara(prestador.isEmpty ? 3 : navAtual);
    return true;
  }

  // ---- aparência ------------------------------------------------------------------ //
  /// Troca as cores de superfície do programa INTEIRO, na hora (não grava nada).
  void aplicarAparencia(String fundo, String cartoes) {
    aparenciaAtual = Aparencia(fundo, cartoes);
    fundoPrevia.value = null;
    aoMudarAparencia();
  }
}
