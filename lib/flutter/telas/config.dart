/// Tela CONFIGURAÇÕES: cada aba é uma coluna rolável de cartões. O que é do prestador em uso
/// (dados, tributos, certificado, ambiente, e-mail) e o que é do programa inteiro
/// (personalização, leitor de PDF, backup, sincronização do Cofre).
///
/// A tela é guardada POR PRESTADOR: só é remontada na 1ª vez, na troca de prestador ou quando
/// invalidada (ex.: depois de importar um certificado).
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../app/app.dart';
import '../app/atualizacao.dart';
import '../app/correio.dart' show esquecerConfigEmail;
import '../app/doacao.dart' show BotaoContribuir;
import '../app/logs.dart' show exportarLogsSuporte, diasLogsSuporte;
import '../app/noticias.dart' show Noticias, metaNoticias;
import '../app/prestador_novo.dart'
    show BotaoBusca, completarPeloCnpj, escolherIdentidadeA1, extensoesCertificadoA1, nomeDoSujeito, tiposDocumento;
import '../acesso/acesso.dart'
    show chaveAnimacaoLogin, chaveDoUsuario, metaAnimacaoLogin, metaTarjaProducao;
import '../app/sistema.dart' show abrirEndereco, abrirCaminho;
import '../editor/editor_rico.dart';
import '../kit/arquivos.dart';
import '../kit/campo.dart';
import '../kit/contorno_campo.dart' show PadraoControles;
import '../kit/flet.dart';
import '../kit/formatos.dart';
import '../kit/tabela.dart' show estiloBotaoDaLinha;
import '../kit/tamanhos_arquivo.dart';
import '../nucleo.dart' show Nucleo, Preferencias;
import '../tema.dart';
import 'cofre.dart' show intervaloTexto;
import 'conferencia_numeracao.dart';
import 'municipios.dart';

const _emailFontes = [
  'Arial',
  'Verdana',
  'Tahoma',
  'Georgia',
  'Times New Roman',
  'Courier New',
];
const _emailTamanhos = ['10', '11', '12', '14', '16', '18', '24'];

/// Largura da mensagem (barra + texto do editor, código HTML): a barra do editor cabe numa
/// linha só e alinha com "E-mail remetente | Nome do remetente" (320+10+320).
const _emailLargura = 650.0;
const _emailVariaveis = [
  '{numero}',
  '{chave}',
  '{tomador}',
  '{prestador}',
  '{valor}',
  '{url_consulta}',
  '{url_consulta_full}',
];

const _textoSenhaMestra =
    'Com ela e o arquivo dados.db abre-se o banco inteiro em qualquer '
    'computador e redefine-se o usuário master. Sem ela, se as senhas dos '
    'usuários forem esquecidas, os dados do banco não podem ser recuperados.';

const _metaPdfNativo =
    'ui.pdf_nativo'; // "0" = abrir PDF no leitor padrão do Windows

/// Dica dos controles que, no modo cliente, ficam só com o servidor.
const _soNoServidor = 'No modo cliente, isto só pode ser feito no servidor.';

/// Dica do que o servidor configura para todos os computadores.
const _configuradoNoServidor = 'Configurado no Baiacu NFS-e Server.';

/// Dica da numeração travada pelo servidor.
const _ambienteFixo =
    'O servidor mantém ambiente, série e número iguais em todos os computadores.';

/// (chave, rótulo) dos percentuais de tributos do prestador.
const _tributosPrestador = [
  ('pAliqPis', 'PIS'),
  ('pAliqCofins', 'COFINS'),
  ('irrf', 'IRRF'),
  ('csll', 'CSLL'),
  ('pTotTribFed', 'Federal'),
  ('pTotTribEst', 'Estadual'),
  ('pTotTribMun', 'Municipal'),
];

const _opcoesAmbiente = [
  Opcao(ambProducao, 'Produção'),
  Opcao(ambHomologacao, 'Homologação'),
];

/// Como o registro escreve um valor (o mesmo jeito de sempre: 'texto', True/False, {…}).
String _repr(Object? v) => switch (v) {
  null => 'None',
  true => 'True',
  false => 'False',
  String s => "'$s'",
  Map m =>
    '{${m.entries.map((e) => '${_repr(e.key)}: ${_repr(e.value)}').join(', ')}}',
  Iterable l => '[${l.map(_repr).join(', ')}]',
  _ => '$v',
};

String _mb(num bytes) => tamanhoArquivo(bytes);

/// Arredondamento "do banco" (meio vai para o par), como o dos rótulos de sempre.
double _arredPar(double x) {
  final f = x.floorToDouble();
  final d = x - f;
  if (d > 0.5) return f + 1;
  if (d < 0.5) return f;
  return f % 2 == 0 ? f : f + 1;
}

Widget _moldura(List<Widget> filhos) => SizedBox(
  width: 900,
  child: cartao(
    Ct(
      padding: const EdgeInsets.all(20),
      child: col(
        filhos,
        espaco: 12,
        idLayout: 'Grupo.config.cartao.${(filhos.first as Tx).valor}',
      ),
    ),
  ),
);

Widget _tituloCartao(String t) => Tx(
  t,
  tam: Letra.subtitulo,
  peso: FontWeight.bold,
  largura: TamanhosConfiguracoes.rotuloT.largura,
  altura: TamanhosConfiguracoes.rotuloT.altura,
  idLayout: 'TamanhosConfiguracoes.rotuloT:$t',
);

Widget _nota(String t, {String? dica}) => Tx(
  t,
  dica: dica,
  tam: Letra.apoio,
  cor: Colors.grey.shade700,
  largura: TamanhosConfiguracoes.rotuloT2.largura,
  altura: TamanhosConfiguracoes.rotuloT2.altura,
  idLayout: 'TamanhosConfiguracoes.rotuloT2:$t',
);

class TelaConfig extends StatefulWidget {
  const TelaConfig({super.key, required this.app});
  final App app;

  @override
  State<TelaConfig> createState() => ConfigState();
}

class ConfigState extends State<TelaConfig> {
  App get app => widget.app;

  bool _montada = false;
  String? _montadaPara;
  bool _temPrestador = false;
  int _geracao = 0;
  List<_Cartao> _cartoes = const [];

  /// Cada leitura da tela ganha um número: a resposta de uma leitura que outra mais nova
  /// substituiu (troca rápida de prestador) é jogada fora.
  int _pedidoMontagem = 0;

  /// Motivo de a última leitura ter falhado (a tela mostra com o botão de tentar de novo).
  String? _falhaMontagem;
  int _leituraCertificados = 0;

  /// Arquivo .pfx escolhido em cada cartão de certificado (sobrevive à remontagem da tela).
  final Map<String, String> certCaminhos = {};

  _CartaoPrestador? _prestador;
  _CartaoTributos? _tributos;
  List<_Cartao> _certificados = const [];
  _CartaoAmbiente? _ambiente;
  _CartaoEmail? _email;
  late _CartaoPersonalizacao _personalizacao;
  late _CartaoGeral _geral;
  late _CartaoInicializacao _inicializacao;
  late _CartaoNoticias _noticias;
  late _CartaoPdf _pdf;
  late _CartaoBanco _banco;
  late _CartaoBackupAutomatico _backupAuto;
  late _CartaoProtecao _protecao;
  late _CartaoSenhaMestra _senhaMestra;
  late _CartaoSincronizacao _sincronizacao;
  late _CartaoEmissao _emissao;
  late _CartaoAtualizacao _atualizacao;
  late _CartaoLogs _logs;
  late _CartaoTabelas _tabelas;
  late _CartaoRedutor _redutor;
  late _CartaoApoio _apoio;

  @override
  void initState() {
    super.initState();
    app.aoEntrar[3] = _entrar;
    app.retravarConfig = retravar;
    app.abrirCertificados = _abrirCertificados;
    app.abrirAmbiente = _abrirAmbiente;
    // Quando é a primeira tela do programa (sem prestador ativo) ninguém "entra" nela: monta-se
    // sozinha, depois do primeiro quadro.
    if (app.navAtual == 3) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _entrar();
      });
    }
  }

  @override
  void dispose() {
    if (app.abrirCertificados == _abrirCertificados) app.abrirCertificados = null;
    if (app.abrirAmbiente == _abrirAmbiente) app.abrirAmbiente = null;
    for (final c in _cartoes) {
      c.descartar();
    }
    super.dispose();
  }

  void _entrar() {
    if (!app.temPermissao('config')) return;
    unawaited(app.atualizarRegrasServidor().then((_) {
      if (mounted) {
        for (final c in _cartoes) {
          c.redesenhar();
        }
      }
    }));
    if (_montada && _montadaPara == app.prestador) {
      unawaited(_inicializacao.ler());
      // A emissão avança o próximo número com a tela guardada: ele é relido a cada entrada.
      _ambiente?.reler();
      return;
    }
    unawaited(_lerEMontar());
  }

  /// Lê o que os cartões mostram (no Modo Cliente, do servidor e em paralelo) e só então os
  /// monta. No modo normal a leitura responde na hora e a tela sai no mesmo quadro.
  Future<void> _lerEMontar() async {
    final pedido = ++_pedidoMontagem;
    final prestador = app.prestador;
    final tempo = Stopwatch()..start();
    // Os cartões de outro prestador saem da tela enquanto os novos são lidos: nada é editado
    // nem salvo com os dados do prestador anterior.
    if (_montada && _montadaPara != prestador) {
      retravar();
      setState(() => _montada = false);
    }
    _Leitura dados;
    try {
      // Pronta (modo normal): nada espera e os cartões saem neste mesmo passo.
      final lida = _Leitura.ler(app);
      dados = lida is Future<_Leitura> ? await lida : lida;
    } catch (e) {
      if (pedido != _pedidoMontagem || !mounted) return;
      registrar('Falha ao ler as Configurações: $e', nivel: 'error');
      setState(() {
        _montada = false;
        _falhaMontagem = '$e';
      });
      return;
    }
    if (pedido != _pedidoMontagem || !mounted) return;
    if (app.prestador != prestador) return _lerEMontar();
    final leitura = tempo.elapsedMilliseconds;
    _falhaMontagem = null;
    _montar(dados);
    final montagem = tempo.elapsedMilliseconds - leitura;
    setState(() {});
    // Até o primeiro quadro desenhado com os cartões: se passou do limite, o log diz quanto foi
    // (e quanto disso foi a leitura e a montagem).
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final total = tempo.elapsedMilliseconds;
      if (total >= _limiteAberturaMs) {
        unawaited(
          registrar(
            'Configurações demorou $total ms para abrir (leitura: $leitura ms, '
            'montagem dos cartões: $montagem ms).',
            nivel: 'warning',
          ),
        );
      }
    });
  }

  static const _limiteAberturaMs = 300;

  /// Controlador das abas principais (o aviso de certificado vencendo e a falha da emissão trocam
  /// de aba por ele).
  TabController? _abasPrincipais;
  static const _abaCertificado = 1;
  static const _abaAmbiente = 2;

  /// Vai para as Configurações, aba Certificado (do prestador ativo).
  void _abrirCertificados() => _abrirAba(_abaCertificado);

  /// Vai para as Configurações, aba Ambiente (a numeração do prestador ativo).
  void _abrirAmbiente() => _abrirAba(_abaAmbiente);

  /// Aba pedida pelo atalho enquanto a tela ainda lê os dados (a primeira entrada, ou outro
  /// prestador): as abas novas nascem nela. Sem isso a montagem chegava depois da troca e a tela
  /// abria em Prestador.
  int? _abaPedida;

  void _abrirAba(int aba) {
    app.irPara(3);
    if (app.navAtual != 3) return; // falta permissão: a janela de autorização cuida
    _abaPedida = aba;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !_montada || _abaPedida != aba) return;
      _abaPedida = null;
      if (_temPrestador) _abasPrincipais?.animateTo(aba);
    });
  }

  /// A próxima entrada na tela a monta de novo (ex.: o certificado mudou).
  void invalidar() => _montadaPara = null;

  void _montar(_Leitura dados) {
    final velhos = _cartoes;
    final tem = app.prestador.isNotEmpty;
    _temPrestador = tem;
    // Avançado reúne, em sub-abas, o que não é do dia a dia.
    _email = tem ? _CartaoEmail(this, dados.email) : null;
    _pdf = _CartaoPdf(this);
    _banco = _CartaoBanco(this);
    _backupAuto = _CartaoBackupAutomatico(
      this,
      dados.backupAutomatico,
      dados.falhaBackupAutomatico,
    );
    _protecao = _CartaoProtecao(this, dados.protecao);
    _senhaMestra = _CartaoSenhaMestra(this);
    _sincronizacao = _CartaoSincronizacao(
      this,
      dados.cofreConfig,
      dados.cofreIntervalos,
      dados.cofreUltima,
    );
    _emissao = _CartaoEmissao(this, dados.avisoLotes);
    _prestador = tem ? _CartaoPrestador(this, dados.prestadorForm) : null;
    _tributos = tem
        ? _CartaoTributos(this, dados.tributos, dados.tributosFaltando)
        : null;
    _certificados = tem ? _cartoesDeCertificado(dados.certificados) : const [];
    _ambiente = tem ? _CartaoAmbiente(this, dados.numeracao) : null;
    _personalizacao = _CartaoPersonalizacao(this);
    _geral = _CartaoGeral(this);
    _inicializacao = _CartaoInicializacao(this);
    _noticias = _CartaoNoticias(this);
    _atualizacao = _CartaoAtualizacao(this);
    _logs = _CartaoLogs(this);
    _tabelas = _CartaoTabelas(this);
    _redutor = _CartaoRedutor(this);
    _apoio = _CartaoApoio(this);
    _cartoes = [
      ?_email,
      _pdf,
      _banco,
      _backupAuto,
      _protecao,
      _senhaMestra,
      _sincronizacao,
      _emissao,
      ?_prestador,
      ?_tributos,
      ..._certificados,
      ?_ambiente,
      _personalizacao,
      _geral,
      _inicializacao,
      _noticias,
      _atualizacao,
      _logs,
      _tabelas,
      _redutor,
      _apoio,
    ];
    _geracao++;
    _montada = true;
    _montadaPara = app.prestador;
    // Os de antes ainda estão na tela até o próximo quadro.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      for (final c in velhos) {
        c.descartar();
      }
    });
  }

  /// Certificado próprio, um cartão por procurador e o de adicionar procurador.
  List<_Cartao> _cartoesDeCertificado(_Certificados lidos) {
    final procuradores = lidos.procuradores;
    return [
      _CartaoCertificado(this, info: lidos.proprio),
      for (final (i, p) in procuradores.indexed)
        _CartaoCertificado(
          this,
          tipo: _TipoCert.procurador,
          procurador: p,
          numero: i + 1,
          info: lidos.info[p] ?? const {},
        ),
      _CartaoCertificado(
        this,
        tipo: _TipoCert.novoProcurador,
        numero: procuradores.length + 1,
      ),
    ];
  }

  /// Remonta só os cartões de certificado (um procurador entrou ou saiu), sem tirar o usuário
  /// da aba em que está.
  Future<void> recarregarCertificados() async {
    if (!_temPrestador || !mounted) return;
    final leitura = ++_leituraCertificados;
    final prestador = app.prestador;
    _Certificados lidos;
    try {
      final v = _Leitura.certificadosDe(prestador);
      lidos = v is Future<_Certificados> ? await v : v;
    } catch (e) {
      registrar('Falha ao reler os certificados: $e', nivel: 'error');
      if (mounted) app.toast('Não foi possível atualizar os certificados: $e', erro: true);
      return;
    }
    if (leitura != _leituraCertificados || !mounted || !_temPrestador ||
        app.prestador != prestador || _montadaPara != prestador) {
      return;
    }
    final velhos = _certificados;
    _certificados = _cartoesDeCertificado(lidos);
    _cartoes = [
      for (final c in _cartoes)
        if (!velhos.contains(c)) c,
      ..._certificados,
    ];
    setState(() {});
    WidgetsBinding.instance.addPostFrameCallback((_) {
      for (final c in velhos) {
        c.descartar();
      }
    });
  }

  /// Re-trava TODOS os cartões, descartando o que não foi salvo (ao trocar de aba interna,
  /// de tela no painel lateral e pelo Esc). Travar um cartão já travado é inofensivo.
  /// Devolve true se havia alguma edição aberta.
  bool retravar() {
    var havia = false;
    for (final cartao in List.of(_cartoes)) {
      for (final trava in List.of(cartao.travas)) {
        try {
          havia = trava() || havia;
        } catch (_) {
          // cartão fora da página não pode travar a navegação
        }
      }
    }
    return havia;
  }

  // ---- deletar o prestador em uso ------------------------------------------------------------ //
  void confirmarDeletarPrestador() {
    final doc = app.prestador;
    if (doc.isEmpty) return;
    late final Dialogo d1, d2;
    late final TextEditingController campo;
    var apagando = false;
    final vermelho = Colors.red.shade700;

    void travar(bool sim) {
      apagando = sim;
      d1.atualizar();
      d2.atualizar();
    }

    Future<void> feito() async {
      app.cofreApagando.remove(doc); // já saiu da lista de prestadores
      registrar(
        'Prestador DELETADO: ${formatarDocumento(doc)}',
        nivel: 'warning',
      );
      app.fecharEsta(d2); // os dois avisos (o de cima primeiro)
      app.fecharEsta(d1);
      app.toast('Prestador ${formatarDocumento(doc)} deletado.');
      // Sem a lista nova, o seletor ainda teria o apagado: a troca espera por ela.
      if (!await app.recarregarPrestadores() || !app.viva) return;
      final resto = app.ddPrestador.opcoes;
      final novo = resto.isEmpty ? '' : resto.first.chave;
      app.ddPrestador.por(novo);
      await app.trocarPrestador(novo);
      if (!mounted) return;
      _entrar();
      app.atualizar();
    }

    void falhou(String msg) {
      app.cofreApagando.remove(doc);
      travar(false);
      app.toast(msg, erro: true);
    }

    void deletar() {
      if (apagando) return;
      if (soDoc(campo.text) != soDoc(doc)) {
        app.toast(
          'Documento não confere. Digite exatamente para confirmar.',
          erro: true,
        );
        return;
      }
      // Documento conferido: ainda falta dizer que SIM num segundo aviso — é dele o botão
      // que apaga de fato.
      app.mostrarDialogo(d2);
    }

    void deletarMesmo() {
      if (apagando) return;
      // Para o que estiver rodando em nome dele (sincronização do Cofre, reenvio da fila) e
      // apaga em segundo plano: com muitas notas e arquivos leva alguns segundos, e a tela
      // não pode ficar congelada nesse meio-tempo.
      app.cofreApagando.add(
        doc,
      ); // antes do cancelamento: a sincronização vê ao parar
      app.cofreCancelarSinc?.call();
      app.pararFila?.call();
      travar(true);
      app.emSegundoPlano(() async {
        try {
          await chamar<Object?>('cadastro.delete_prestador', {
            'documento': doc,
          });
        } catch (e) {
          registrar(
            'Falha ao deletar o prestador ${formatarDocumento(doc)}: $e',
            nivel: 'error',
          );
          falhou('$e');
          return;
        }
        await feito();
        // Depois, sem prender a tela: as DANFSe temporárias do Cofre saem, o arquivo do
        // banco de notas devolve o espaço das notas apagadas e a cópia de segurança é
        // refeita a partir dele.
        try {
          await chamar<Object?>('cofre.limpar_temporarios', {
            'mais_velhos_que_s': 0,
          });
          // No modo cliente, o banco de notas é do servidor, que cuida dele.
          if (!Nucleo.modoCliente) {
            await chamar<Object?>('cofre.compactar_arquivo');
          }
        } catch (e) {
          // o prestador já foi apagado; isto é faxina
          registrar(
            'Falha ao compactar o banco de notas depois da exclusão: $e',
            nivel: 'error',
          );
        }
      });
    }

    d2 = Dialogo(
      titulo: (_) => LinhaTitulo([
        Icon(Icons.warning_amber, color: vermelho),
        textoTitulo('Tem certeza?'),
      ], espaco: 10),
      largura: 520,
      conteudo: (_) => col(
        [
          Tx(
            'O prestador ${formatarDocumento(doc)} e TUDO o que é dele vão ser '
            'apagados agora, de vez: cadastro, clientes, certificado, numeração '
            'e todas as notas dele guardadas no Cofre, emitidas e recebidas.',
            largura: TamanhosConfiguracoes
                .rotuloOPrestadorFormatarDocumentoDocETUDOOQue
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloOPrestadorFormatarDocumentoDocETUDOOQue
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloOPrestadorFormatarDocumentoDocETUDOOQue',
          ),
          Tx(
            'Isto não pode ser desfeito.',
            peso: FontWeight.bold,
            cor: vermelho,
            largura: TamanhosConfiguracoes.rotuloIstoNaoPodeSerDesfeito.largura,
            altura: TamanhosConfiguracoes.rotuloIstoNaoPodeSerDesfeito.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloIstoNaoPodeSerDesfeito',
          ),
        ],
        justa: true,
        espaco: 10,
        idLayout: 'Grupo.config.col.2',
      ),
      acoes: (_) => [
        Botao.texto(
          'Não, voltar',
          aoClicar: app.fecharDialogo,
          desabilitado: apagando,
          largura: TamanhosConfiguracoes.botaoNaoVoltar.largura,
          altura: TamanhosConfiguracoes.botaoNaoVoltar.altura,
          idLayout: 'TamanhosConfiguracoes.botaoNaoVoltar',
        ),
        Botao(
          apagando ? 'Apagando…' : 'Sim, deletar tudo',
          icone: Icones.excluir,
          fundo: vermelho,
          cor: Colors.white,
          desabilitado: apagando,
          aoClicar: deletarMesmo,
          largura:
              TamanhosConfiguracoes.botaoApagandoApagandoSimDeletarTudo.largura,
          altura:
              TamanhosConfiguracoes.botaoApagandoApagandoSimDeletarTudo.altura,
          idLayout: 'TamanhosConfiguracoes.botaoApagandoApagandoSimDeletarTudo',
        ),
      ],
      idLayout: 'Janela.config.Dialogo.1',
    );
    d1 = Dialogo(
      titulo: (_) => LinhaTitulo([
        Icon(Icons.warning_amber, color: vermelho),
        textoTitulo('Deletar prestador'),
      ], espaco: 10),
      largura: 560,
      conteudo: (_) => col(
        [
          Tx(
            'Você vai apagar PERMANENTEMENTE o prestador ${formatarDocumento(doc)} '
            'e todos os seus dados: clientes, grupos, certificado, numeração e '
            'todas as notas dele guardadas no Cofre, emitidas e recebidas. Não há '
            'como desfazer.',
            largura: TamanhosConfiguracoes
                .rotuloVoceVaiApagarPERMANENTEMENTEOPrestadorFormatarDocumentoDoc
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloVoceVaiApagarPERMANENTEMENTEOPrestadorFormatarDocumentoDoc
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloVoceVaiApagarPERMANENTEMENTEOPrestadorFormatarDocumentoDoc',
          ),
          CampoTexto(
            controle: campo,
            rotulo: 'Digite o documento para confirmar',
            largura: TamanhosConfiguracoes
                .campoDigiteODocumentoParaConfirmar
                .largura,
            dica: formatarDocumento(doc),
            desabilitado: apagando,
            altura:
                TamanhosConfiguracoes.campoDigiteODocumentoParaConfirmar.altura,
            idLayout:
                'TamanhosConfiguracoes.campoDigiteODocumentoParaConfirmar',
          ),
        ],
        justa: true,
        espaco: 12,
        idLayout: 'Grupo.config.col.3',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          desabilitado: apagando,
          largura: TamanhosConfiguracoes.botaoCancelar.largura,
          altura: TamanhosConfiguracoes.botaoCancelar.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar',
        ),
        Botao(
          'Deletar definitivamente',
          icone: Icones.excluir,
          fundo: vermelho,
          cor: Colors.white,
          desabilitado: apagando,
          aoClicar: deletar,
          largura: TamanhosConfiguracoes.botaoDeletarDefinitivamente.largura,
          altura: TamanhosConfiguracoes.botaoDeletarDefinitivamente.altura,
          idLayout: 'TamanhosConfiguracoes.botaoDeletarDefinitivamente',
        ),
      ],
      idLayout: 'Janela.config.Dialogo.2',
    );
    campo = d1.texto();
    app.mostrarDialogo(d1);
  }

  // ---- desenho ----------------------------------------------------------------------------------- //
  @override
  Widget build(BuildContext context) {
    final falha = _falhaMontagem;
    if (!_montada && falha != null) {
      return col(
        [
          Tx(
            'Configurações',
            tam: Letra.titulo,
            peso: FontWeight.bold,
            largura: TamanhosConfiguracoes.rotuloConfiguracoes.largura,
            altura: TamanhosConfiguracoes.rotuloConfiguracoes.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloConfiguracoes',
          ),
          Tx(
            'Não foi possível carregar as Configurações: $falha',
            cor: Theme.of(context).colorScheme.error,
            idLayout: 'Config.rotuloFalhaLeitura',
          ),
          Botao(
            'Tentar de novo',
            icone: Icons.refresh,
            aoClicar: () {
              setState(() => _falhaMontagem = null);
              _entrar();
            },
            idLayout: 'Config.botaoTentarDeNovo',
          ),
        ],
        espaco: 12,
        cruzado: CrossAxisAlignment.start,
        idLayout: 'Grupo.config.falhaLeitura',
      );
    }
    if (!_montada) return const SizedBox.expand();
    final tem = _temPrestador;
    // Cada aba é uma coluna rolável com os cartões correspondentes.
    Widget painel(List<_Cartao> cartoes) => Ct(
      padding: const EdgeInsets.fromLTRB(0, 14, 0, 0),
      child: col(
        [for (final c in cartoes) _Quadro(c)],
        espaco: 18,
        rolar: true,
        idLayout:
            'Grupo.config.painel.${cartoes.map((c) => c.runtimeType.toString()).join('.')}',
      ),
    );
    // Trocar de aba (ou de sub-aba) com uma edição aberta re-trava o cartão (segurança).
    void aoMudar(int _) => retravar();

    final outros = Ct(
      padding: const EdgeInsets.fromLTRB(0, 6, 0, 0),
      child: Abas(
        key: ValueKey('outros-$_geracao'),
        secundaria: true,
        inicial: tem ? 0 : 2,
        desabilitadas: tem ? const {} : const {0, 1},
        aoMudar: (indice) {
          aoMudar(indice);
          if (indice == 2) unawaited(_inicializacao.ler());
        },
        rotulos: const [
          ('E-mail', Icons.email_outlined),
          ('PDF', Icons.picture_as_pdf_outlined),
          ('Sistema', Icons.computer_outlined),
        ],
        paineis: [
          tem ? painel([_email!]) : const Ct(),
          tem ? painel([_pdf]) : const Ct(),
          painel([if (tem) _geral, _inicializacao, _noticias]),
        ], idLayout: 'Abas.config.outros',
      ),
    );
    final geral = Ct(
      padding: const EdgeInsets.fromLTRB(0, 6, 0, 0),
      child: Abas(
        key: ValueKey('geral-$_geracao'),
        secundaria: true,
        aoMudar: aoMudar,
        rotulos: const [
          ('Backup', Icons.backup_outlined),
          ('Cofre', Icons.lock_outlined),
          ('Atualizações', Icons.system_update_alt),
          ('Emissão', Icons.send_outlined),
          ('Logs', Icons.article_outlined),
        ],
        paineis: [
          painel([_banco, _backupAuto, _protecao, _senhaMestra]),
          painel([_sincronizacao]),
          painel([_atualizacao]),
          painel([_emissao, _tabelas, _redutor]),
          painel([_logs]),
        ], idLayout: 'Abas.config.geral',
      ),
    );
    return col(
      [
        Tx(
          'Configurações',
          tam: Letra.titulo,
          peso: FontWeight.bold,
          largura: TamanhosConfiguracoes.rotuloConfiguracoes.largura,
          altura: TamanhosConfiguracoes.rotuloConfiguracoes.altura,
          idLayout: 'TamanhosConfiguracoes.rotuloConfiguracoes',
        ),
        Expanded(
          // Instalações sem prestador também podem acessar as configurações gerais.
          child: Abas(
            key: ValueKey('config-$_geracao'),
            inicial: tem ? (_abaPedida ?? 0) : 5,
            desabilitadas: tem ? const {} : const {0, 1, 2},
            aoMudar: aoMudar,
            aoCriar: (c) {
              _abasPrincipais = c;
              _abaPedida = null;
            },
            rotulos: const [
              ('Prestador', Icons.badge),
              ('Certificado', Icons.verified_user),
              ('Ambiente', Icons.tune),
              ('Personalização', Icons.palette_outlined),
              ('Outros', Icons.more_horiz),
              ('Geral', Icons.settings_outlined),
              ('Apoie este projeto', Icons.favorite_border),
            ],
            paineis: [
              tem ? painel([_prestador!, _tributos!]) : const Ct(),
              tem ? painel(_certificados) : const Ct(),
              tem ? painel([_ambiente!]) : const Ct(),
              painel([_personalizacao]),
              outros,
              geral,
              painel([_apoio]),
            ], idLayout: 'Abas.config.principal',
          ),
        ),
      ],
      espaco: 12,
      idLayout: 'Grupo.config.col.5',
    );
  }
}

// ------------------------------------------------------------------------------------------- //
// Base dos cartões
// ------------------------------------------------------------------------------------------- //
/// Um cartão das Configurações: guarda os campos e o que eles têm AGORA (lidos uma vez, quando
/// a tela é montada) e se redesenha sozinho.
/// O que os cartões mostram ao abrir, lido antes de montá-los. No Modo Cliente cada leitura vai
/// ao servidor, e todas correm juntas; no modo normal respondem na hora.
class _Leitura {
  Map<String, dynamic> prestadorForm = const {};
  Map<String, String> tributos = const {};
  List<String> tributosFaltando = const [];
  _Certificados certificados = _Certificados.vazio;
  Map<String, dynamic> email = const {};
  _Numeracao numeracao = const _Numeracao(null, '', null);
  late Map<String, dynamic> avisoLotes;
  late Map<String, dynamic> cofreConfig;
  late List<num> cofreIntervalos;
  num? cofreUltima;
  late Map<String, dynamic> protecao;
  Map? backupAutomatico;
  String? falhaBackupAutomatico;

  /// No modo normal tudo responde na hora e a leitura sai pronta, no mesmo passo (a tela abre
  /// no mesmo quadro, como antes). No Modo Cliente devolve um Future com as leituras do
  /// servidor correndo juntas.
  static FutureOr<_Leitura> ler(App app) {
    final d = _Leitura();
    final p = app.prestador;
    final pendentes = <Future<void>>[];
    // Valor pronto: guardado na hora. Future: entra em [pendentes]. Sem [aoFalhar], a falha
    // derruba a leitura inteira (a tela mostra o erro e "Tentar de novo").
    void parte<T>(
      FutureOr<T> Function() ler,
      void Function(T) guardar, [
      void Function(Object)? aoFalhar,
    ]) {
      try {
        final v = ler();
        if (v is Future<T>) {
          pendentes.add(
            aoFalhar == null
                ? v.then(guardar)
                : v.then(guardar, onError: (Object e) => aoFalhar(e)),
          );
        } else {
          guardar(v);
        }
      } catch (e, pilha) {
        if (aoFalhar != null) {
          aoFalhar(e);
        } else {
          pendentes.add(Future<void>.error(e, pilha));
        }
      }
    }

    if (p.isNotEmpty) {
      final doPrestador = {'prestador': p};
      parte(
        () => agoraMapa('cadastro.get_prestador_form', doPrestador),
        (v) => d.prestadorForm = v,
      );
      parte(
        () => agoraPares('cadastro.read_tributos', doPrestador),
        (pares) => d.tributos = {for (final (k, v) in pares) k: v},
      );
      parte(() => _CartaoTributos.faltando(p), (v) => d.tributosFaltando = v);
      parte(() => certificadosDe(p), (v) => d.certificados = v);
      parte(
        () => agoraMapa('correio.get_settings', doPrestador),
        (v) => d.email = v,
      );
      parte(
        () => emSeguida(
          _CartaoAmbiente.ambienteGravado(app, p),
          (String? ambiente) => _Numeracao.ler(p, ambiente),
        ),
        (v) => d.numeracao = v,
      );
    }
    parte(() => agoraMapa('lotes.config_aviso'), (v) => d.avisoLotes = v);
    parte(() => agoraMapa('cofre.config'), (v) => d.cofreConfig = v);
    parte(
      () => agora<List>('cofre.intervalos'),
      (v) => d.cofreIntervalos = v.cast<num>(),
    );
    // Só o servidor sabe da última rodada automática; sem ela, o texto fica sem a data.
    if (Nucleo.modoCliente) {
      parte(
        () => agora<num>('cofre.ultima_automatica'),
        (v) => d.cofreUltima = v,
        (_) {},
      );
    }
    parte(
      () => agoraMapa('cofre.situacao_protecao'),
      (v) => d.protecao = v,
    );
    // No Modo Cliente os bancos são do servidor: nada a ler aqui.
    if (!Nucleo.modoCliente) {
      parte(
        () => agoraMapa('backup.automatico_situacao'),
        (v) => d.backupAutomatico = v,
        (e) => d.falhaBackupAutomatico = '$e',
      );
    }
    if (pendentes.isEmpty) return d;
    // Future.wait devolve o erro de verdade (o `.wait` de registros o embrulharia).
    return Future.wait<void>(pendentes).then((_) => d);
  }

  /// Os dados do certificado próprio e os de cada procurador do prestador (na hora no modo
  /// normal; no Modo Cliente, um Future com as leituras em paralelo).
  static FutureOr<_Certificados> certificadosDe(String prestador) {
    FutureOr<Map<String, dynamic>> info(String cert) =>
        agoraMapa('cadastro.cert_info', {'prestador': prestador, 'cert': cert});
    return emSeguida(
      agoraJuntas([
        info(prestador),
        agora<List>('cadastro.list_procuradores', {'prestador': prestador}),
      ]),
      (List<Object?> lidos) {
        final proprio = lidos[0] as Map<String, dynamic>;
        final nomes = (lidos[1] as List).cast<String>();
        return emSeguida(
          agoraJuntas([for (final n in nomes) info(n)]),
          (List<Object?> infos) => _Certificados(proprio, nomes, {
            for (final (i, n) in nomes.indexed)
              n: infos[i] as Map<String, dynamic>,
          }),
        );
      },
    );
  }
}

class _Certificados {
  const _Certificados(this.proprio, this.procuradores, this.info);
  static const vazio = _Certificados({}, [], {});
  final Map<String, dynamic> proprio;
  final List<String> procuradores;
  final Map<String, Map<String, dynamic>> info;
}

abstract class _Cartao extends ChangeNotifier {
  _Cartao(this.pai);
  final ConfigState pai;
  App get app => pai.app;
  bool _vivo = true;

  /// "Travas" do cartão: cada uma re-trava uma edição descartando o que não foi salvo e
  /// devolve true se havia edição aberta (ver [ConfigState.retravar]).
  final List<bool Function()> travas = [];

  void redesenhar() {
    if (_vivo) notifyListeners();
  }

  Widget construir(BuildContext context);

  @mustCallSuper
  void descartar() {
    if (!_vivo) return;
    _vivo = false;
    dispose();
  }
}

class _Quadro extends StatelessWidget {
  const _Quadro(this.cartao);
  final _Cartao cartao;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: cartao,
    builder: (context, _) => cartao.construir(context),
  );
}

class _CartaoGeral extends _Cartao {
  _CartaoGeral(super.pai);

  void _mudou(bool? valor) {
    app.exigirPermissao('config.geral', () {
      final ativado = valor == true;
      try {
        Preferencias.gravarJa(
          metaMinimizarAoFechar,
          ativado ? '1' : '0',
          prestador: app.prestador,
        );
        app.minimizarAoFechar = ativado;
        redesenhar();
      } catch (e) {
        app.toast('Não foi possível gravar a preferência: $e', erro: true);
      }
    });
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Fechamento do programa'),
    Marcar(
      idLayout: 'Checkbox.config.minimizarAoFechar',
      rente: true,
      valor: app.minimizarAoFechar,
      rotulo: 'Mover para a bandeja do sistema ao clicar no X',
      aoMudar: _mudou,
    ),
    _nota(
      'Clique no ícone do Baiacu na bandeja para restaurar a janela. '
      'Para encerrar, clique com o botão direito no ícone e escolha Sair.',
    ),
  ]);
}

class _CartaoInicializacao extends _Cartao {
  _CartaoInicializacao(super.pai) {
    unawaited(ler());
  }

  static const _janela = MethodChannel('baiacu/janela');
  bool? _ativo;
  bool _ocupado = false;

  Future<void> ler() async {
    if (!_vivo || _ocupado) return;
    _ocupado = true;
    try {
      _ativo = await _janela.invokeMethod<bool>('inicializacaoAutomatica');
    } catch (_) {
      _ativo = null;
    } finally {
      _ocupado = false;
      redesenhar();
    }
  }

  void _mudar(bool? valor) {
    app.exigirPermissao('config.geral', () async {
      if (!_vivo || _ocupado) return;
      _ocupado = true;
      redesenhar();
      try {
        _ativo = await _janela.invokeMethod<bool>(
          'definirInicializacaoAutomatica', valor == true,
        );
      } catch (e) {
        if (_vivo) {
          app.toast('Não foi possível salvar a inicialização automática. $e', erro: true);
        }
      } finally {
        _ocupado = false;
        redesenhar();
      }
    });
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Inicialização automática'),
    Marcar(
      idLayout: TamanhosConfiguracoes.marcarInicializacaoAutomatica.id,
      valor: _ativo == true,
      rotulo: 'Iniciar o programa ao ligar o computador',
      aoMudar: _ativo == null || _ocupado ? null : _mudar,
    ),
    _nota('Abre o Baiacu ao entrar nesta conta do Windows.'),
  ]);
}

class _CartaoNoticias extends _Cartao {
  _CartaoNoticias(super.pai);

  void _mudou(bool? valor) {
    app.exigirPermissao('config.geral', () {
      final ativado = valor == true;
      try {
        Preferencias.gravarJa(metaNoticias, ativado ? '1' : '0');
        Noticias.de(app).definirAtivas(ativado);
        redesenhar();
      } catch (e) {
        app.toast('Não foi possível gravar a preferência: $e', erro: true);
      }
    });
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Notícias da NFS-e'),
    Marcar(
      idLayout: 'Checkbox.config.noticias',
      valor: Noticias.de(app).ativas,
      rotulo: 'Mostrar o botão Notícias no topo',
      aoMudar: _mudou,
    ),
    _nota(
      'Avisa sobre as publicações oficiais do portal gov.br/nfse, como Notas Técnicas, '
      'mudanças de layout e novos documentos. Desligado, o portal não é consultado.',
    ),
  ]);
}

/// Um valor editável do cartão: como ler e como pôr de volta.
class _Valor {
  const _Valor(this.ler, this.por);
  final Object? Function() ler;
  final void Function(Object?) por;
}

_Valor _texto(TextEditingController c) =>
    _Valor(() => c.text, (v) => c.text = v as String);

_Valor _lista(Suspensa s) => _Valor(() => s.valor, (v) {
  s.por(v as String?);
  s.avisar();
});

/// Par de botões Editar/Salvar de um cartão.
///
/// Começa TRAVADO. "Editar" pede a senha do nível e libera; "Salvar" chama `salvar` (que
/// devolve true em sucesso) e re-trava. Sair da aba/tela SEM salvar volta aos valores de
/// quando a edição foi aberta.
class _Edicao {
  _Edicao(
    this.dono, {
    required this.permissao,
    required this.titulo,
    required this.salvar,
    required this.valores,
    this.rotuloSalvar = 'Salvar',
    this.rotuloEditar = 'Editar',
    this.focar,
  }) {
    dono.travas.add(retravarDescartando);
  }

  final _Cartao dono;
  final String permissao;
  final String titulo;
  final FutureOr<bool> Function() salvar;
  final String rotuloSalvar;
  final String rotuloEditar;
  final List<_Valor> valores;

  /// O primeiro controle do cartão. O programa sempre PEDIU o foco para ele ao liberar, mas o
  /// pedido chegava antes de o campo deixar de estar desabilitado e não tinha efeito: liberar
  /// a edição nunca moveu o foco, e continua assim.
  final FocusNode? focar;

  bool aberto = false;
  bool _salvando = false;
  List<Object?> _guardados = const [];

  bool get travado => !aberto || _salvando;

  void _destravar() {
    _guardados = [for (final v in valores) v.ler()];
    aberto = true;
    dono.redesenhar();
  }

  void _aoSalvar() {
    if (_salvando) return;
    final resultado = salvar();
    if (resultado is bool) {
      if (resultado) {
        aberto = false;
        dono.redesenhar();
      }
      return;
    }
    _salvando = true;
    dono.redesenhar();
    unawaited(_acompanharSalvamento(resultado));
  }

  Future<void> _acompanharSalvamento(Future<bool> resultado) async {
    try {
      if (await resultado) aberto = false;
    } finally {
      _salvando = false;
      dono.redesenhar();
    }
  }

  bool retravarDescartando() {
    if (!aberto) return false;
    for (var i = 0; i < valores.length; i++) {
      try {
        valores[i].por(_guardados[i]);
      } catch (_) {}
    }
    aberto = false;
    dono.redesenhar();
    return true;
  }

  /// `bloqueio`: motivo de a edição estar indisponível (vira a dica do botão desabilitado).
  List<Widget> botoes({String? bloqueio}) => [
    if (!aberto)
      Botao.contorno(
        rotuloEditar,
        icone: Icones.editar,
        desabilitado: bloqueio != null,
        dica: bloqueio,
        aoClicar: () =>
            dono.app.exigirPermissao(permissao, _destravar, titulo: titulo),
        largura: TamanhosConfiguracoes.botaoEditar.largura,
        altura: TamanhosConfiguracoes.botaoEditar.altura,
        idLayout: 'TamanhosConfiguracoes.botaoEditar',
      )
    else
      Botao(
        rotuloSalvar,
        icone: Icons.save,
        desabilitado: _salvando,
        aoClicar: _aoSalvar,
        largura: TamanhosConfiguracoes.botaoRotuloSalvar.largura,
        altura: TamanhosConfiguracoes.botaoRotuloSalvar.altura,
        idLayout: 'TamanhosConfiguracoes.botaoRotuloSalvar',
      ),
  ];
}

// ------------------------------------------------------------------------------------------- //
// Prestador
// ------------------------------------------------------------------------------------------- //
class _CartaoPrestador extends _Cartao {
  _CartaoPrestador(super.pai, Map<String, dynamic> pf) {
    String s(String k) => (pf[k] as String?) ?? '';
    // Tipo e documento são a IDENTIDADE do prestador (é com ela que o cadastro, o
    // certificado, a numeração e as notas estão guardados): ficam SEMPRE travados, mostrando
    // o documento do prestador em uso. Para outro documento, cria-se outro prestador.
    final doc = soDoc(app.prestador);
    _tipo = Suspensa(opcoes: tiposDocumento)
      ..por(doc.length == 11 ? 'CPF' : 'CNPJ');
    _doc.text = doc;
    _nomeExib.text = s('nome_exib');
    _im.text = s('IM');
    _nome.text = s('xNome');
    _fone.text = s('fone');
    _email.text = s('email');
    _locEmi.text = s('cLocEmi');
    _simp = Suspensa(
      opcoes: const [
        Opcao('1', '1 - Não optante'),
        Opcao('2', '2 - MEI'),
        Opcao('3', '3 - ME/EPP'),
      ],
    )..por(s('opSimpNac'));
    _regAp.text = s('regApTribSN');
    _regEsp.text = s('regEspTrib');
    _edicao = _Edicao(
      this,
      permissao: 'config.prestador',
      titulo: 'Editar prestador',
      salvar: _salvar,
      rotuloSalvar: 'Salvar dados do prestador',
      // tipo e documento: fora (travados)
      valores: [
        _texto(_nomeExib),
        _texto(_im),
        _texto(_nome),
        _texto(_fone),
        _texto(_email),
        _texto(_locEmi),
        _lista(_simp),
        _texto(_regAp),
        _texto(_regEsp),
      ],
      focar: _focoNomeExib,
    );
  }

  late final Suspensa _tipo, _simp;
  late final _Edicao _edicao;
  final _doc = TextEditingController();
  final _nomeExib = TextEditingController();
  final _focoNomeExib = FocusNode();
  final _im = TextEditingController();
  final _nome = TextEditingController();
  final _fone = TextEditingController();
  final _email = TextEditingController();
  final _locEmi = TextEditingController();
  final _regAp = TextEditingController();
  final _regEsp = TextEditingController();
  var _buscando = false;

  @override
  void descartar() {
    for (final c in [
      _doc,
      _nomeExib,
      _im,
      _nome,
      _fone,
      _email,
      _locEmi,
      _regAp,
      _regEsp,
    ]) {
      c.dispose();
    }
    _focoNomeExib.dispose();
    _tipo.dispose();
    _simp.dispose();
    super.descartar();
  }

  Future<void> _preencherDoCertificado() async {
    final prestador = app.prestador;
    String sujeito;
    try {
      sujeito =
          await agora<String?>('cadastro.cert_subject', {
            'prestador': prestador,
            'cert': prestador, // o certificado PRÓPRIO, nunca o de um procurador
          }) ??
          '';
    } catch (e) {
      app.toast('Não foi possível ler o certificado: $e', erro: true);
      return;
    }
    // a edição fechou ou o prestador mudou enquanto a leitura andava
    if (!_vivo || _edicao.travado || app.prestador != prestador) return;
    if (sujeito.isEmpty) {
      app.toast(
        'Não foi possível ler o certificado (configure-o abaixo).',
        erro: true,
      );
      return;
    }
    final nome = nomeDoSujeito(sujeito);
    if (nome.isNotEmpty) {
      _nome.text = nome;
      redesenhar();
      app.toast('Nome preenchido a partir do certificado.');
    }
  }

  Map<String, Object?> _formAtual() => {
    'tipo_doc': _tipo.valor ?? 'CNPJ',
    'documento': _doc.text,
    'nome_exib': _nomeExib.text,
    'IM': _im.text,
    'xNome': _nome.text,
    'fone': _fone.text,
    'email': _email.text,
    'cLocEmi': _locEmi.text,
    'opSimpNac': _simp.valor ?? '1',
    'regApTribSN': _regAp.text,
    'regEspTrib': _regEsp.text.isEmpty ? '0' : _regEsp.text,
  };

  /// Completa o cadastro pela consulta pública do CNPJ: o núcleo preenche só os campos vazios e
  /// põe o regime do Simples que a Receita informa. Nada é gravado até "Salvar".
  void _buscarCnpj() {
    final numero = soDoc(_doc.text);
    if (numero.length != 14) {
      app.toast('A busca é só para CNPJ.', erro: true);
      return;
    }
    if (_buscando) return;
    _buscando = true;
    final prestador = app.prestador;
    final antes = _formAtual();
    app.toast('Consultando CNPJ…');
    app.emSegundoPlano(() async {
      Map r;
      try {
        r = await completarPeloCnpj(numero, antes, origem: 'config');
      } catch (e) {
        app.toast('Falha ao consultar CNPJ: $e', erro: true);
        return;
      } finally {
        _buscando = false;
      }
      // a edição fechou ou o prestador mudou enquanto a consulta andava
      if (_edicao.travado || app.prestador != prestador) return;
      final novo = Map<String, Object?>.from(r['form'] as Map);
      String v(Map<String, Object?> m, String k) => '${m[k] ?? ''}';
      // só o campo que continua como estava quando a consulta saiu (o que foi digitado
      // durante a consulta fica)
      for (final (controle, chave) in [
        (_nomeExib, 'nome_exib'),
        (_nome, 'xNome'),
        (_fone, 'fone'),
        (_email, 'email'),
        (_locEmi, 'cLocEmi'),
        (_regAp, 'regApTribSN'),
      ]) {
        if (controle.text == v(antes, chave) && controle.text != v(novo, chave)) {
          controle.text = v(novo, chave);
        }
      }
      if ((_simp.valor ?? '1') == v(antes, 'opSimpNac') &&
          v(novo, 'opSimpNac').isNotEmpty) {
        _simp.por(v(novo, 'opSimpNac'));
      }
      redesenhar();
      app.toast(
        (r['mensagem'] as String?) ?? 'Dados preenchidos pelo CNPJ.',
      );
    });
  }

  Future<bool> _salvar() async {
    final novo = _formAtual();
    final prestador = app.prestador;
    try {
      // A conferência é local (responde na hora; no navegador, pelo servidor); a gravação vai
      // ao servidor no Modo Cliente.
      final conferido = agora<List>('cadastro.prestador_validate', {'form': novo});
      final erros = (conferido is Future<List> ? await conferido : conferido)
          .cast<String>();
      if (erros.isNotEmpty) {
        app.toast('Corrija: ${erros.join('; ')}', erro: true);
        return false;
      }
      await agora<Object?>('cadastro.save_prestador_form', {
        'prestador': prestador,
        'form': novo,
      });
    } catch (e) {
      app.toast('$e', erro: true);
      return false;
    }
    registrar('Dados do prestador salvos (prestador=$prestador)');
    app.toast('Dados do prestador salvos.');
    // o nome de exibição pode ter mudado: a lista de prestadores é refeita
    if (await app.recarregarPrestadores() && app.prestador == prestador) {
      app.ddPrestador.por(prestador);
      app.ddPrestador.avisar();
    }
    app.atualizar();
    return true;
  }

  @override
  Widget construir(BuildContext context) {
    final t = _edicao.travado;
    return _moldura([
      _tituloCartao('Prestador'),
      // PRIMEIRO campo: nome de exibição
      lin(
        [
          CampoTexto(
            controle: _nomeExib,
            foco: _focoNomeExib,
            rotulo: 'Nome de exibição (lista de prestadores)',
            largura: TamanhosConfiguracoes
                .campoNomeDeExibicaoListaDePrestadores
                .largura,
            maximo: 40,
            dica: 'Ex.: Matriz SP, Loja Centro…',
            desabilitado: t,
            altura: TamanhosConfiguracoes
                .campoNomeDeExibicaoListaDePrestadores
                .altura,
            idLayout:
                'TamanhosConfiguracoes.campoNomeDeExibicaoListaDePrestadores',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.1',
      ),
      divisor(),
      lin(
        [
          ListaSuspensa(
            estado: _tipo,
            rotulo: 'Tipo',
            largura: TamanhosConfiguracoes.campoTipo.largura!,
            desabilitado: true,
            altura: TamanhosConfiguracoes.campoTipo.altura,
            idLayout: 'TamanhosConfiguracoes.campoTipo',
          ),
          CampoTexto(
            controle: _doc,
            rotulo: 'Documento',
            largura: TamanhosConfiguracoes.campoDocumento.largura,
            desabilitado: true,
            altura: TamanhosConfiguracoes.campoDocumento.altura,
            idLayout: 'TamanhosConfiguracoes.campoDocumento',
          ),
          if (soDoc(_doc.text).length == 14)
            BotaoBusca(
              'Buscar CNPJ e completar os campos vazios',
              'cnpj_find.svg',
              () => app.exigirPermissao(
                'config.prestador',
                _buscarCnpj,
                titulo: 'Editar prestador',
              ),
              inerte: t,
              largura: TamanhosConfiguracoes.botaoBuscarCNPJ.largura,
              altura: TamanhosConfiguracoes.botaoBuscarCNPJ.altura,
              idLayout: 'TamanhosConfiguracoes.botaoBuscarCNPJ',
            ),
          CampoTexto(
            controle: _im,
            rotulo: 'Inscrição municipal',
            largura: TamanhosConfiguracoes.campoInscricaoMunicipal.largura,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoInscricaoMunicipal.altura,
            idLayout: 'TamanhosConfiguracoes.campoInscricaoMunicipal',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.2',
      ),
      lin(
        [
          CampoTexto(
            controle: _nome,
            rotulo: 'Nome / Razão social',
            largura: TamanhosConfiguracoes.campoRazaoSocialNome.largura,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoRazaoSocialNome.altura,
            idLayout: 'TamanhosConfiguracoes.campoRazaoSocialNome',
          ),
          Botao.contorno(
            'Preencher do certificado',
            icone: Icons.badge,
            desabilitado: t,
            aoClicar: _preencherDoCertificado,
            largura: TamanhosConfiguracoes.botaoPreencherDoCertificado.largura,
            altura: TamanhosConfiguracoes.botaoPreencherDoCertificado.altura,
            idLayout: 'TamanhosConfiguracoes.botaoPreencherDoCertificado',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.3',
      ),
      lin(
        [
          CampoTexto(
            controle: _fone,
            rotulo: 'Telefone',
            largura: TamanhosConfiguracoes.campoTelefone.largura,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoTelefone.altura,
            idLayout: 'TamanhosConfiguracoes.campoTelefone',
          ),
          CampoTexto(
            controle: _email,
            rotulo: 'E-mail',
            largura: TamanhosConfiguracoes.campoEMail.largura,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoEMail.altura,
            idLayout: 'TamanhosConfiguracoes.campoEMail',
          ),
          CampoMunicipio(
            codigo: _locEmi,
            rotulo: 'Cód. Muni. (cLocEmi)',
            tamanho: TamanhosConfiguracoes.campoCLocEmiMunicipioIBGE,
            desabilitado: t,
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.4',
      ),
      lin(
        [
          ListaSuspensa(
            estado: _simp,
            rotulo: 'opSimpNac',
            largura: TamanhosConfiguracoes.campoOpSimpNac.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoOpSimpNac.altura,
            idLayout: 'TamanhosConfiguracoes.campoOpSimpNac',
          ),
          CampoTexto(
            controle: _regAp,
            rotulo: 'regApTribSN',
            largura: TamanhosConfiguracoes.campoRegApTribSN.largura,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoRegApTribSN.altura,
            idLayout: 'TamanhosConfiguracoes.campoRegApTribSN',
          ),
          CampoTexto(
            controle: _regEsp,
            rotulo: 'regEspTrib',
            largura: TamanhosConfiguracoes.campoRegEspTrib.largura,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoRegEspTrib.altura,
            idLayout: 'TamanhosConfiguracoes.campoRegEspTrib',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.5',
      ),
      // "Deletar prestador" fica na MESMA linha do Editar, encostado à direita. Sempre
      // ativo, com a senha de nível 4.
      lin([
        ..._edicao.botoes(),
        const Expanded(child: SizedBox()),
        Botao.contorno(
          'Deletar prestador',
          icone: Icones.excluir,
          cor: Colors.red.shade700,
          dica:
              'Remove TODOS os dados deste prestador (clientes, grupos, certificado, '
              'numeração e NFS-e emitidas). Irreversível.',
          aoClicar: () => app.exigirPermissao(
            'config.prestador.excluir',
            pai.confirmarDeletarPrestador,
            titulo: 'Deletar prestador',
          ),
          largura: TamanhosConfiguracoes.botaoDeletarPrestador.largura,
          altura: TamanhosConfiguracoes.botaoDeletarPrestador.altura,
          idLayout: 'TamanhosConfiguracoes.botaoDeletarPrestador',
        ),
      ], idLayout: 'Grupo.config.lin.6'),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Tributos do prestador
// ------------------------------------------------------------------------------------------- //
/// Os percentuais de tributos DESTE prestador. Valem para todos os clientes e serviços dele;
/// o cadastro de cada serviço (e a tela Emitir) pode usar outro percentual só naquele
/// serviço. Um prestador novo nasce com eles em branco.
class _CartaoTributos extends _Cartao {
  _CartaoTributos(
    super.pai,
    Map<String, String> trib,
    List<String> falta,
  ) {
    for (final (chave, _) in _tributosPrestador) {
      _campos[chave] = TextEditingController(
        text: pctVirgula(trib[chave] ?? ''),
      );
    }
    _edicao = _Edicao(
      this,
      permissao: 'config.tributos',
      titulo: 'Editar tributos do prestador',
      salvar: _salvar,
      rotuloSalvar: 'Salvar tributos',
      valores: [for (final c in _campos.values) _texto(c)],
      focar: _foco,
    );
    _situacao(falta);
  }

  final Map<String, TextEditingController> _campos = {};
  final _foco = FocusNode();
  late final _Edicao _edicao;
  String _aviso = '';

  @override
  void descartar() {
    for (final c in _campos.values) {
      c.dispose();
    }
    _foco.dispose();
    super.descartar();
  }

  /// Os tributos do prestador ainda em branco.
  static FutureOr<List<String>> faltando(String prestador) => emSeguida(
    agora<List>('cadastro.tributos_faltando', {'prestador': prestador}),
    (List l) => l.cast<String>(),
  );

  void _situacao(List<String> falta) {
    _aviso = falta.isEmpty
        ? ''
        : 'Falta preencher: ${falta.join(', ')}. Sem eles, a emissão só '
              'sai dos serviços que informam o próprio percentual. Se o tributo '
              'não se aplica, preencha 0.';
  }

  Future<bool> _salvar() async {
    final prestador = app.prestador;
    Map<String, String> novo;
    try {
      novo = {
        for (final (k, v) in await agoraPares('cadastro.save_tributos', {
          'prestador': prestador,
          'valores': {for (final e in _campos.entries) e.key: e.value.text},
        }))
          k: v,
      };
    } on ErroNucleo catch (e) {
      if (e.eValor) {
        app.toast('$e', erro: true);
      } else {
        registrar(
          'Falha ao salvar os tributos do prestador: $e',
          nivel: 'error',
        );
        app.toast('Não foi possível salvar os tributos: $e', erro: true);
      }
      return false;
    } catch (e) {
      registrar('Falha ao salvar os tributos do prestador: $e', nivel: 'error');
      app.toast('Não foi possível salvar os tributos: $e', erro: true);
      return false;
    }
    registrar(
      'Tributos do prestador salvos (prestador=$prestador): ${_repr(novo)}',
    );
    List<String>? falta;
    try {
      falta = await faltando(prestador);
    } catch (e) {
      // Salvos estão; só o aviso de campos em branco fica o de antes.
      registrar('Falha ao conferir os tributos em branco: $e', nivel: 'warning');
    }
    if (!_vivo) return true;
    for (final e in _campos.entries) {
      e.value.text = pctVirgula(novo[e.key] ?? '');
    }
    if (falta != null) _situacao(falta);
    redesenhar();
    app.toast('Tributos do prestador salvos.');
    // O serviço que estiver aberto na Emitir mostra os percentuais HERDADOS de quando foi
    // carregado: recarrega (sem perder a descrição e o valor já digitados lá).
    app.tributosDoPrestadorMudaram?.call();
    return true;
  }

  @override
  Widget construir(BuildContext context) {
    final t = _edicao.travado;
    var primeiro = true;
    Widget campo(String chave) {
      final rotulo = _tributosPrestador.firstWhere((e) => e.$1 == chave).$2;
      final foco = primeiro ? _foco : null;
      primeiro = false;
      return CampoTexto(
        controle: _campos[chave]!,
        foco: foco,
        rotulo: rotulo,
        largura: TamanhosConfiguracoes.campoRotulo.largura,
        textoSufixo: const Tx('%', idLayout: 'Texto.config.texto1358'),
        mascara: pctVirgula,
        desabilitado: t,
        altura: TamanhosConfiguracoes.campoRotulo.altura,
        idLayout: 'TamanhosConfiguracoes.campoRotulo:$chave',
      );
    }

    Widget titulo(String s) => Tx(
      s,
      tam: Letra.texto,
      peso: FontWeight.w600,
      largura: TamanhosConfiguracoes.rotuloS.largura,
      altura: TamanhosConfiguracoes.rotuloS.altura,
      idLayout: 'TamanhosConfiguracoes.rotuloS:$s',
    );
    return _moldura([
      _tituloCartao('Tributos'),
      _nota(
        'Percentuais deste prestador: valem para todos os clientes e serviços dele. '
        'No cadastro de cada serviço (Clientes) e na tela Emitir dá para usar outro '
        'percentual só naquele serviço.',
      ),
      titulo('Cálculo próprio de PIS/COFINS'),
      _nota(
        'Só em notas com competência até 28/02/2027. De março em diante o PIS e a COFINS saem da nota, '
        'e a retenção das contribuições fica só com a CSLL. O IBS e a CBS não têm percentual aqui: '
        'a SEFIN aplica as alíquotas oficiais na emissão.',
      ),
      lin(
        [campo('pAliqPis'), campo('pAliqCofins')],
        quebra: true,
        idLayout: 'Grupo.config.lin.7',
      ),
      titulo('Retenções de IRRF/Contribuições Sociais'),
      lin(
        [campo('irrf'), campo('csll')],
        quebra: true,
        idLayout: 'Grupo.config.lin.8',
      ),
      titulo('Totais aproximados dos tributos'),
      lin(
        [campo('pTotTribFed'), campo('pTotTribEst'), campo('pTotTribMun')],
        quebra: true,
        idLayout: 'Grupo.config.lin.9',
      ),
      if (_aviso.isNotEmpty)
        Tx(
          _aviso,
          tam: Letra.apoio,
          cor: Colors.orange.shade800,
          largura: TamanhosConfiguracoes.rotuloAviso.largura,
          altura: TamanhosConfiguracoes.rotuloAviso.altura,
          idLayout: 'TamanhosConfiguracoes.rotuloAviso',
        ),
      lin(_edicao.botoes(), idLayout: 'Grupo.config.lin.10'),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Certificados: o próprio do prestador, um cartão por procurador e o de adicionar procurador
// ------------------------------------------------------------------------------------------- //
enum _TipoCert { proprio, procurador, novoProcurador }

class _CartaoCertificado extends _Cartao {
  _CartaoCertificado(
    super.pai, {
    this.tipo = _TipoCert.proprio,
    this.procurador = '',
    this.numero = 0,
    Map<String, dynamic> info = const {},
  }) {
    _info = tipo == _TipoCert.novoProcurador ? const <String, dynamic>{} : info;
    _certNome = (_info['cert_name'] as String?) ?? '';
    _edicao = _Edicao(
      this,
      permissao: 'config.certificados',
      titulo: tipo == _TipoCert.novoProcurador
          ? 'Adicionar procurador'
          : 'Atualizar certificado',
      salvar: _salvar,
      rotuloEditar: tipo == _TipoCert.novoProcurador
          ? 'Adicionar procurador…'
          : 'Editar',
      rotuloSalvar: tipo == _TipoCert.proprio
          ? 'Salvar certificado'
          : 'Salvar certificado do procurador',
      valores: [_texto(_senha)],
      focar: _focoEscolher,
    );
  }

  final _TipoCert tipo;

  /// Nome do certificado do procurador (no cartão dele).
  final String procurador;

  /// Posição do procurador no título (Procurador 1, 2, 3…); no cartão de adicionar, a próxima.
  final int numero;
  late final Map<String, dynamic> _info;
  late final String _certNome;
  late final _Edicao _edicao;
  final _senha = TextEditingController();
  final _focoEscolher = FocusNode();

  /// Cada cartão guarda o seu .pfx escolhido (sobrevive à remontagem da tela).
  String get _chave => tipo == _TipoCert.procurador ? procurador : tipo.name;
  String get _caminho => pai.certCaminhos[_chave] ?? '';

  String get _quem {
    final titular = (_info['titular'] as String?) ?? '';
    final doc = formatarDocumento((_info['documento'] as String?) ?? '');
    return titular.isEmpty ? doc : '$titular ($doc)';
  }

  @override
  void descartar() {
    _senha.dispose();
    _focoEscolher.dispose();
    super.descartar();
  }

  Future<void> _escolher() async {
    String? arquivo;
    try {
      arquivo = await escolherArquivo(
        titulo: tipo == _TipoCert.proprio
            ? 'Selecionar certificado A1'
            : 'Selecionar certificado A1 do procurador',
        extensoes: extensoesCertificadoA1,
      );
    } catch (e) {
      app.toast('Não foi possível abrir o diálogo: $e', erro: true);
      return;
    }
    if (arquivo != null && arquivo.isNotEmpty) {
      pai.certCaminhos[_chave] = arquivo;
      redesenhar();
    }
  }

  var _salvandoCertificado = false;

  Future<bool> _salvar() async {
    if (_salvandoCertificado) return false;
    _salvandoCertificado = true;
    try {
      return await _importarCertificado();
    } finally {
      _salvandoCertificado = false;
    }
  }

  Future<bool> _importarCertificado() async {
    final caminho = _caminho;
    if (caminho.isEmpty) {
      app.toast('Selecione o arquivo do certificado primeiro.', erro: true);
      return false;
    }
    final prestador = app.prestador;
    final senha = _senha.text;
    final proprio = tipo == _TipoCert.proprio;
    bool aindaVale() => app.viva && _vivo && app.prestador == prestador &&
        _caminho == caminho && _senha.text == senha;
    String? salvo;
    await app.emSegundoPlano(() async {
      try {
        final identidade = await escolherIdentidadeA1(
          app, caminho, senha, aindaVale: aindaVale,
        );
        if (identidade == null || !aindaVale()) return;
        if (identidade['apto'] != true) {
          app.toast(
            (identidade['impedimento'] as String?) ??
                'Para emitir pelo Baiacu, use uma chave RSA compatível.',
            erro: true,
          );
          return;
        }
        salvo = await chamar<String>(
          proprio
              ? 'cadastro.import_certificate'
              : 'cadastro.import_certificate_procurador',
          {
            'prestador': prestador,
            'caminho': caminho,
            'senha': senha,
            'sha256': identidade['sha256'],
          },
        );
      } catch (e) {
        app.toast('$e', erro: true);
      }
    });
    final nome = salvo;
    if (nome == null) return false;
    if (!app.viva || app.prestador != prestador) return true;
    await app.certificadosMudaram();
    if (!_vivo || app.prestador != prestador) return true;
    pai.certCaminhos.remove(_chave);
    _senha.text = '';
    registrar(
      proprio
          ? 'Certificado importado/atualizado para prestador=${app.prestador}'
          : 'Certificado de procurador importado/atualizado: $nome',
    );
    app.toast(
      proprio
          ? 'Certificado atualizado.'
          : 'Certificado do procurador salvo. A SEFIN confere a procuração '
                'eletrônica no envio de cada nota.',
    );
    // Um procurador novo ganha o seu cartão; os demais mostram os dados novos.
    WidgetsBinding.instance.addPostFrameCallback(
      (_) => pai.recarregarCertificados(),
    );
    app.atualizar();
    return true;
  }

  void _excluir() =>
      app.exigirPermissao('config.certificados.excluir', _confirmarExclusao);

  void _confirmarExclusao() {
    late final Dialogo d;
    final vermelho = Colors.red.shade700;
    final proprio = tipo == _TipoCert.proprio;

    var excluindo = false;
    Future<void> excluir() async {
      if (excluindo) return;
      excluindo = true;
      final prestador = app.prestador;
      try {
        await agora<Object?>('cadastro.delete_certificate', {
          'prestador': prestador,
          'cert': _certNome,
        });
      } catch (e) {
        app.toast('$e', erro: true);
        return;
      } finally {
        excluindo = false;
      }
      app.fecharEsta(d);
      registrar(
        'Certificado EXCLUÍDO do prestador=$prestador: $_certNome',
        nivel: 'warning',
      );
      app.toast('Certificado excluído.');
      if (!app.viva || app.prestador != prestador) return;
      await app.certificadosMudaram();
      pai.certCaminhos.remove(_chave);
      await pai.recarregarCertificados();
      app.atualizar();
    }

    d = Dialogo(
      titulo: (_) => LinhaTitulo([
        Icon(Icons.warning_amber, color: vermelho),
        textoTitulo('Excluir certificado'),
      ], espaco: 10),
      largura: 520,
      conteudo: (_) => col(
        [
          Tx(
            proprio
                ? 'O certificado próprio do prestador ($_quem) será apagado deste '
                      'programa. As emissões e o Cofre passam a usar o certificado de '
                      'um procurador, se houver; sem nenhum, não será possível emitir.'
                : 'O certificado do procurador $_quem será apagado deste prestador. '
                      'Os serviços marcados para assinar com ele vão pedir outra escolha '
                      'na tela Emitir.',
            largura: TamanhosConfiguracoes.rotuloExcluirCertificado.largura,
            altura: TamanhosConfiguracoes.rotuloExcluirCertificado.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloExcluirCertificado',
          ),
          Tx(
            'As notas já emitidas não mudam. Para voltar a usar este certificado, '
            'será preciso importar o .pfx de novo.',
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            largura: TamanhosConfiguracoes.rotuloExcluirCertificadoNota.largura,
            altura: TamanhosConfiguracoes.rotuloExcluirCertificadoNota.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloExcluirCertificadoNota',
          ),
        ],
        justa: true,
        espaco: 10,
        idLayout: 'Grupo.config.col.excluirCertificado',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosConfiguracoes.botaoCancelar.largura,
          altura: TamanhosConfiguracoes.botaoCancelar.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar',
        ),
        Botao(
          'Excluir certificado',
          icone: Icones.excluir,
          fundo: vermelho,
          cor: Colors.white,
          aoClicar: excluir,
          largura:
              TamanhosConfiguracoes.botaoConfirmarExcluirCertificado.largura,
          altura: TamanhosConfiguracoes.botaoConfirmarExcluirCertificado.altura,
          idLayout: 'TamanhosConfiguracoes.botaoConfirmarExcluirCertificado',
        ),
      ],
      idLayout: 'Janela.config.Dialogo.excluirCertificado',
    );
    app.mostrarDialogo(d);
  }

  /// Bloco com os dados do certificado atual (titular, documento, validade, dias restantes).
  Widget _dados() {
    if (_info['ok'] == true) {
      // O núcleo manda a data em UTC; a validade aparece na data local, como na seleção.
      final ate = DateTime.tryParse((_info['not_after'] as String?) ?? '')?.toLocal();
      final venc = ate == null ? '—' : diaBr(ate);
      final dias = (_info['dias_restantes'] as num?)?.toInt();
      Color cor;
      String texto;
      if (dias == null) {
        (cor, texto) = (Colors.grey.shade700, venc);
      } else if (dias < 0) {
        (cor, texto) = (
          Colors.red.shade700,
          '$venc — VENCIDO há ${dias.abs()} dia(s)',
        );
      } else if (dias <= 30) {
        (cor, texto) = (Colors.red.shade700, '$venc — vence em $dias dia(s)');
      } else if (dias <= 60) {
        (cor, texto) = (
          Colors.orange.shade800,
          '$venc — vence em $dias dia(s)',
        );
      } else {
        (cor, texto) = (
          Colors.green.shade700,
          '$venc — $dias dia(s) restantes',
        );
      }
      final titular = (_info['titular'] as String?) ?? '';
      return col(
        [
          lin(
            [
              Icon(Icons.verified, color: Colors.green.shade600, size: 18),
              Tx(
                titular.isEmpty ? '—' : titular,
                peso: FontWeight.bold,
                selecionavel: true,
                largura:
                    TamanhosConfiguracoes.rotuloTitularIsEmptyTitular.largura,
                altura:
                    TamanhosConfiguracoes.rotuloTitularIsEmptyTitular.altura,
                idLayout: 'TamanhosConfiguracoes.rotuloTitularIsEmptyTitular',
              ),
            ],
            espaco: 8,
            idLayout: 'Grupo.config.lin.11',
          ),
          Tx(
            'Documento: ${formatarDocumento((_info['documento'] as String?) ?? '')}',
            tam: Letra.apoio,
            cor: Colors.grey.shade800,
            selecionavel: true,
            largura: TamanhosConfiguracoes
                .rotuloDocumentoFormatarDocumentoInfoDocumentoAsString
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloDocumentoFormatarDocumentoInfoDocumentoAsString
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloDocumentoFormatarDocumentoInfoDocumentoAsString',
          ),
          lin(
            [
              Icon(Icones.validade, color: cor, size: 16),
              Tx(
                'Validade: $texto',
                tam: Letra.apoio,
                cor: cor,
                peso: FontWeight.w600,
                largura: TamanhosConfiguracoes.rotuloValidadeTexto.largura,
                altura: TamanhosConfiguracoes.rotuloValidadeTexto.altura,
                idLayout: 'TamanhosConfiguracoes.rotuloValidadeTexto',
              ),
            ],
            espaco: 6,
            idLayout: 'Grupo.config.lin.12',
          ),
          if (tipo == _TipoCert.proprio)
            Tx(
              'Arquivo: $_certNome.pfx',
              tam: Letra.apoio,
              cor: Colors.grey.shade600,
              selecionavel: true,
              largura: TamanhosConfiguracoes.rotuloArquivoCertNomePfx.largura,
              altura: TamanhosConfiguracoes.rotuloArquivoCertNomePfx.altura,
              idLayout: 'TamanhosConfiguracoes.rotuloArquivoCertNomePfx',
            ),
        ],
        espaco: 4,
        idLayout: 'Grupo.config.col.6',
      );
    }
    if (_certNome.isNotEmpty) {
      return Tx(
        'Certificado presente, mas a senha não está validada no cofre. '
        'Reimporte abaixo.',
        tam: Letra.apoio,
        cor: Colors.orange.shade800,
        largura: TamanhosConfiguracoes
            .rotuloCertificadoCertNomePfxPresenteMasASenhaNao
            .largura,
        altura: TamanhosConfiguracoes
            .rotuloCertificadoCertNomePfxPresenteMasASenhaNao
            .altura,
        idLayout:
            'TamanhosConfiguracoes.rotuloCertificadoCertNomePfxPresenteMasASenhaNao',
      );
    }
    return Tx(
      'Nenhum certificado configurado.',
      tam: Letra.apoio,
      cor: Colors.grey.shade700,
      largura: TamanhosConfiguracoes.rotuloNenhumCertificadoConfigurado.largura,
      altura: TamanhosConfiguracoes.rotuloNenhumCertificadoConfigurado.altura,
      idLayout: 'TamanhosConfiguracoes.rotuloNenhumCertificadoConfigurado',
    );
  }

  @override
  Widget construir(BuildContext context) {
    final t = _edicao.travado;
    final novo = tipo == _TipoCert.novoProcurador;
    final titulo = tipo == _TipoCert.proprio
        ? 'Certificado digital A1 - Prestador'
        : 'Certificado digital A1 - Procurador $numero';
    return _moldura([
      _tituloCartao(titulo),
      if (novo)
        _nota(
          'Certificado de quem tem procuração eletrônica deste prestador na Receita '
          '(imobiliária, contador…) ou do responsável legal (e-CPF). A nota sai com os '
          'dados do prestador; o certificado só assina e transmite, e a SEFIN confere a '
          'procuração no envio. Cada procurador ganha um cartão próprio, e a escolha de '
          'quem assina fica na tela Emitir, por serviço.',
        )
      else
        _dados(),
      if (tipo == _TipoCert.procurador)
        _nota(
          'A nota sai com os dados do prestador; este certificado só assina e transmite. '
          'A SEFIN confere a procuração eletrônica no envio.',
        ),
      if (_certNome.isNotEmpty)
        lin(
          [
            Botao.contorno(
              'Excluir certificado',
              icone: Icones.excluir,
              cor: Colors.red.shade700,
              desabilitado: !t,
              aoClicar: _excluir,
              largura: TamanhosConfiguracoes.botaoExcluirCertificado.largura,
              altura: TamanhosConfiguracoes.botaoExcluirCertificado.altura,
              idLayout: 'TamanhosConfiguracoes.botaoExcluirCertificado',
            ),
          ],
          principal: MainAxisAlignment.end,
          idLayout: 'Grupo.config.lin.excluirCertificado',
        ),
      if (!novo || !t) ...[
        divisor(),
        Tx(
          novo
              ? 'Importar certificado do procurador'
              : 'Importar / atualizar certificado',
          peso: FontWeight.w600,
          tam: Letra.texto,
          largura:
              TamanhosConfiguracoes.rotuloImportarAtualizarCertificado.largura,
          altura:
              TamanhosConfiguracoes.rotuloImportarAtualizarCertificado.altura,
          idLayout: 'TamanhosConfiguracoes.rotuloImportarAtualizarCertificado',
        ),
        lin(
          [
            Botao.contorno(
              'Selecionar certificado',
              icone: Icons.folder_open,
              foco: _focoEscolher,
              desabilitado: t,
              aoClicar: _escolher,
              largura: TamanhosConfiguracoes.botaoSelecionarPfx.largura,
              altura: TamanhosConfiguracoes.botaoSelecionarPfx.altura,
              idLayout: 'TamanhosConfiguracoes.botaoSelecionarPfx',
            ),
            _nota(_caminho.isEmpty ? 'Nenhum arquivo selecionado.' : _caminho),
          ],
          quebra: true,
          idLayout: 'Grupo.config.lin.13',
        ),
      ],
      lin(
        [
          if (!novo || !t)
            CampoTexto(
              controle: _senha,
              rotulo: 'Senha do certificado',
              dicaMouse: 'Se o arquivo não tiver senha, deixe em branco.',
              largura: TamanhosConfiguracoes.campoSenhaDoCertificadoPfx.largura,
              senha: true,
              revelarSenha: true,
              desabilitado: t,
              altura: TamanhosConfiguracoes.campoSenhaDoCertificadoPfx.altura,
              idLayout: 'TamanhosConfiguracoes.campoSenhaDoCertificadoPfx',
            ),
          ..._edicao.botoes(),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.14',
      ),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// E-mail
// ------------------------------------------------------------------------------------------- //
class _CartaoEmail extends _Cartao {
  _CartaoEmail(super.pai, Map<String, dynamic> cfg) {
    final padroes = jaMapa('correio.padroes'); // local: responde na hora
    String s(String k) => (cfg[k] as String?) ?? '';
    String ou(String v, String padrao) => v.isEmpty ? padrao : v;
    _assuntoPadrao = padroes['assunto'] as String;
    _mensagemPadrao = padroes['mensagem'] as String;
    _fontePadrao = padroes['fonte_padrao'] as String;
    _tamanhoPadrao = '${padroes['tamanho_padrao']}';

    Suspensa escopo(String valor) =>
        Suspensa(
          opcoes: const [
            Opcao(ambProducao, 'Produção'),
            Opcao(ambHomologacao, 'Homologação'),
            Opcao('ambos', 'Ambos'),
          ],
        )..por(
          const {ambProducao, ambHomologacao, 'ambos'}.contains(valor)
              ? valor
              : 'ambos',
        );

    _ativo = cfg['ativo'] == true;
    _ddAtivoAmb = escopo(s('ativo_ambientes'));
    _auto = cfg['auto_enviar'] == true;
    _ddAutoAmb = escopo(s('auto_ambientes'));
    _host.text = s('smtp_host');
    _porta.text = ou(s('smtp_port'), '587');
    _ddSeg = Suspensa(
      opcoes: const [
        Opcao('starttls', 'STARTTLS'),
        Opcao('ssl', 'SSL'),
        Opcao('none', 'Nenhuma'),
      ],
    )..por(ou(s('seguranca'), 'starttls'));
    _usuario.text = s('usuario');
    _senhaConfigurada = cfg['senha_configurada'] == true;
    _dicaSenha = _senhaConfigurada
        ? 'Senha já configurada; deixe em branco para manter'
        : 'Informe a senha do SMTP';
    _remetente.text = s('remetente');
    _nome.text = s('nome_remetente');
    _assunto.text = s('assunto');
    _mensagemInicial = ou(s('mensagem'), _mensagemPadrao);
    _msg.text = _mensagemInicial;
    // Delta do HTML salvo. Enquanto o editor tiver o MESMO documento, a mensagem não foi
    // editada e o Salvar/Testar usam o HTML original sem reconverter — converter perderia o
    // que o editor não representa (links, listas, imagens...) mesmo sem o usuário mexer.
    _deltaInicial = ja<String>('email_delta.delta_inicial', {
      'html': _mensagemInicial,
    });
    _delta = _deltaInicial;
    final perdas = ja<List>('email_delta.elementos_nao_suportados', {
      'html': _mensagemInicial,
    }).cast<String>();
    _ajuda =
        'Selecione o texto na mensagem e use a barra para formatar (fonte, '
        'tamanho, negrito, cores). O ícone { } insere variáveis.';
    if (perdas.isNotEmpty) {
      _ajuda +=
          ' Atenção: a mensagem salva tem ${perdas.join(', ')}'
          ', que o editor visual não mantém — ao editar a mensagem, '
          'esses elementos serão removidos.';
    }
    _teste.text = ou(s('remetente'), s('usuario'));
    _edicao = _Edicao(
      this,
      permissao: 'config.email',
      titulo: 'Editar e-mail',
      salvar: _salvar,
      valores: [
        _Valor(() => _ativo, (v) => _ativo = v as bool),
        _lista(_ddAtivoAmb),
        _Valor(() => _auto, (v) => _auto = v as bool),
        _lista(_ddAutoAmb),
        _texto(_host),
        _texto(_porta),
        _lista(_ddSeg),
        _texto(_usuario),
        _texto(_senha),
        _texto(_remetente),
        _texto(_nome),
        _texto(_assunto),
        _texto(_msg),
        _Valor(() => _delta, (v) => _delta = v as String),
        _texto(_teste),
      ],
    );
  }

  late final _Edicao _edicao;
  late final String _assuntoPadrao,
      _mensagemPadrao,
      _fontePadrao,
      _tamanhoPadrao;
  late final String _mensagemInicial, _deltaInicial;
  late String _ajuda;
  late bool _ativo, _auto, _senhaConfigurada;
  late String _dicaSenha;
  late String _delta;
  late final Suspensa _ddAtivoAmb, _ddAutoAmb, _ddSeg;
  bool _htmlVisivel = false;
  bool _testando = false;
  final _host = TextEditingController();
  final _porta = TextEditingController();
  final _usuario = TextEditingController();
  final _senha = TextEditingController();
  final _remetente = TextEditingController();
  final _nome = TextEditingController();
  final _assunto = TextEditingController();
  final _msg = TextEditingController();
  final _teste = TextEditingController();

  @override
  void descartar() {
    for (final c in [
      _host,
      _porta,
      _usuario,
      _senha,
      _remetente,
      _nome,
      _assunto,
      _msg,
      _teste,
    ]) {
      c.dispose();
    }
    _ddAtivoAmb.dispose();
    _ddAutoAmb.dispose();
    _ddSeg.dispose();
    super.descartar();
  }

  String _mensagemAtual() {
    if (_delta.isEmpty ||
        ja<bool>('email_delta.mesmo_documento', {
          'a': _delta,
          'b': _deltaInicial,
        })) {
      return _mensagemInicial; // não editada: HTML original intacto
    }
    final html = ja<String>('email_delta.delta_para_html', {'delta': _delta});
    return html.isEmpty ? _mensagemPadrao : html;
  }

  void _editorMudou(String delta) {
    if (!_vivo) return;
    _delta = delta;
    _msg.text = _mensagemAtual();
  }

  Map<String, Object?> _daTela() => {
    'ativo': _ativo,
    'ativo_ambientes': _ddAtivoAmb.valor ?? 'ambos',
    'auto_enviar': _auto,
    'auto_ambientes': _ddAutoAmb.valor ?? 'ambos',
    'smtp_host': _host.text,
    'smtp_port': _porta.text.isEmpty ? '587' : _porta.text,
    'seguranca': _ddSeg.valor ?? 'starttls',
    'usuario': _usuario.text,
    'remetente': _remetente.text,
    'nome_remetente': _nome.text,
    'assunto': _assunto.text.isEmpty ? _assuntoPadrao : _assunto.text,
    'mensagem': _mensagemAtual(),
    'senha_configurada': _senhaConfigurada,
  };

  String? get _senhaDigitada {
    final s = _senha.text.trim();
    return s.isEmpty ? null : s;
  }

  Future<bool> _salvar() async {
    final settings = _daTela();
    final senha = _senhaDigitada;
    final prestador = app.prestador;
    try {
      await agora<Object?>('correio.save_settings', {
        'prestador': prestador,
        'settings': settings,
        'senha': senha,
      });
    } catch (e) {
      app.toast('$e', erro: true);
      return false;
    }
    // Invalida o que a Consulta guarda (ícone/menu de e-mail por linha) e refaz a página
    // aberta para refletir a mudança na hora.
    esquecerConfigEmail(app);
    if (app.prestador.isNotEmpty) app.recarregarConsulta?.call();
    registrar(
      'Configuração de e-mail salva (prestador=$prestador '
      'ativo=${_repr(settings['ativo'])} [${settings['ativo_ambientes']}] '
      'auto=${_repr(settings['auto_enviar'])} [${settings['auto_ambientes']}])',
    );
    app.toast('Configurações de e-mail salvas.');
    app.atualizar();
    if (_vivo) {
      _senhaConfigurada = _senhaConfigurada || senha != null;
      _senha.text = '';
      _dicaSenha = 'Senha já configurada; deixe em branco para manter';
    }
    return true;
  }

  void _testar() {
    if (!app.temPermissao('config.email.teste')) {
      app.exigirPermissao('config.email.teste', _testar);
      return;
    }
    final settings = _daTela();
    final senha = _senhaDigitada;
    var destino = _teste.text.trim();
    if (destino.isEmpty) destino = settings['remetente'] as String;
    if (destino.isEmpty) destino = settings['usuario'] as String;
    final prestador = app.prestador;
    _testando = true;
    redesenhar();
    final h = app.toastProgresso('Testando envio de e-mail…');
    app.emSegundoPlano(() async {
      try {
        final r = await chamar<Map>('correio.testar', {
          'prestador': prestador,
          'settings': settings,
          'senha': senha,
          'destinatario': destino,
        });
        registrar(
          'Teste de e-mail enviado (prestador=$prestador destino=${r['to']})',
        );
        app.toastFim(h, 'E-mail de teste enviado para ${r['to']}.');
      } catch (e) {
        registrar(
          'Falha no teste de e-mail (prestador=$prestador): $e',
          nivel: 'warning',
        );
        app.toastFim(h, 'Falha no teste de e-mail: $e', erro: true);
      } finally {
        _testando = false;
        redesenhar();
      }
    });
  }

  @override
  Widget construir(BuildContext context) {
    final t = _edicao.travado;
    Widget campo(
      TextEditingController c,
      String rotulo,
      Tamanho tamanho, {
      bool senha = false,
      String? dica,
    }) => CampoTexto(
      controle: c,
      rotulo: rotulo,
      largura: tamanho.largura!,
      altura: tamanho.altura,
      senha: senha,
      revelarSenha: senha,
      dica: dica,
      desabilitado: t,
      idLayout: tamanho.id,
    );
    Widget escopo(Suspensa s) => ListaSuspensa(
      estado: s,
      rotulo: 'Ambiente',
      largura: TamanhosConfiguracoes.campoAmbiente.largura!,
      desabilitado: t,
      altura: TamanhosConfiguracoes.campoAmbiente.altura,
      idLayout: 'TamanhosConfiguracoes.campoAmbiente',
    );

    return _moldura([
      _tituloCartao('E-mail'),
      _nota(
        'Configure o SMTP do prestador para enviar XML e DANFSe ao tomador. ',
      ),
      lin(
        [
          Marcar(
            idLayout: 'Checkbox.config.1',
            valor: _ativo,
            rotulo: 'Habilitar envio por e-mail',
            desabilitado: t,
            aoMudar: (v) {
              _ativo = v ?? false;
              redesenhar();
            },
          ),
          escopo(_ddAtivoAmb),
          // Cada caixa ocupa a linha inteira e começa a sua: rente, como a de cima.
          Marcar(
            idLayout: 'Checkbox.config.2',
            valor: _auto,
            rotulo: 'Enviar automaticamente após emitir',
            desabilitado: t,
            aoMudar: (v) {
              _auto = v ?? false;
              redesenhar();
            },
          ),
          escopo(_ddAutoAmb),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.15',
      ),
      divisor(),
      lin(
        [
          campo(
            _host,
            'Servidor SMTP',
            TamanhosConfiguracoes.campoServidorSMTP,
          ),
          campo(_porta, 'Porta', TamanhosConfiguracoes.campoPorta),
          ListaSuspensa(
            estado: _ddSeg,
            rotulo: 'Segurança',
            largura: TamanhosConfiguracoes.campoSeguranca.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoSeguranca.altura,
            idLayout: 'TamanhosConfiguracoes.campoSeguranca',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.16',
      ),
      lin(
        [
          campo(
            _usuario,
            'Usuário SMTP',
            TamanhosConfiguracoes.campoUsuarioSMTP,
          ),
          campo(
            _senha,
            'Senha/app password',
            TamanhosConfiguracoes.campoSenhaAppPassword,
            senha: true,
            dica: _dicaSenha,
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.17',
      ),
      lin(
        [
          campo(
            _remetente,
            'E-mail remetente',
            TamanhosConfiguracoes.campoEMailRemetente,
          ),
          campo(
            _nome,
            'Nome do remetente',
            TamanhosConfiguracoes.campoNomeDoRemetente,
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.18',
      ),
      lin(
        [campo(_assunto, 'Assunto', TamanhosConfiguracoes.campoAssunto)],
        quebra: true,
        idLayout: 'Grupo.config.lin.19',
      ),
      _nota(
        'Variáveis disponíveis: {numero}, {chave}, {tomador}, {prestador}, {valor}, '
        '{url_consulta}, {url_consulta_full}.',
      ),
      _nota(_ajuda),
      // Editor rico EMBUTIDO: ele é a fonte da verdade; o código HTML só é exibido.
      col(
        [
          EditorRico(
            valor: _delta,
            aoMudar: _editorMudou,
            bloqueado: t || travado(context),
            placeholder: 'Escreva a mensagem do e-mail…',
            fontes: _emailFontes,
            tamanhos: _emailTamanhos,
            fontePadrao: _fontePadrao,
            tamanhoPadrao: _tamanhoPadrao,
            variaveis: _emailVariaveis,
            largura: _emailLargura,
            altura: 320,
          ),
          Botao.texto(
            _htmlVisivel ? 'Ocultar código HTML' : 'Mostrar código HTML',
            icone: Icons.code,
            cor: Colors.grey.shade700,
            aoClicar: () {
              _htmlVisivel = !_htmlVisivel;
              redesenhar();
            },
            largura: TamanhosConfiguracoes
                .botaoHtmlVisivelOcultarCodigoHTMLMostrarCodigoHTML
                .largura,
            altura: TamanhosConfiguracoes
                .botaoHtmlVisivelOcultarCodigoHTMLMostrarCodigoHTML
                .altura,
            idLayout:
                'TamanhosConfiguracoes.botaoHtmlVisivelOcultarCodigoHTMLMostrarCodigoHTML',
          ),
          if (_htmlVisivel)
            Ct(
              child: CampoTexto(
                controle: _msg,
                rotulo: 'Código HTML (gerado pelo editor)',
                largura:
                    TamanhosConfiguracoes
                        .campoCodigoHTMLGeradoPeloEditor
                        .largura ??
                    (_emailLargura),
                variasLinhas: true,
                minLinhas: 3,
                maxLinhas: 8,
                tamanhoTexto: Letra.campo,
                somenteLeitura: true,
                desabilitado: t,
                altura: TamanhosConfiguracoes
                    .campoCodigoHTMLGeradoPeloEditor
                    .altura,
                idLayout:
                    'TamanhosConfiguracoes.campoCodigoHTMLGeradoPeloEditor',
              ),
            ),
        ],
        espaco: 8,
        justa: true,
        idLayout: 'Grupo.config.col.7',
      ),
      divisor(),
      lin(
        [
          campo(
            _teste,
            'E-mail para teste',
            TamanhosConfiguracoes.campoEMailParaTeste,
          ),
          // o teste também nasce travado; libera junto no Editar
          Botao.contorno(
            _testando ? 'Testando...' : 'Testar',
            icone: Icons.send,
            desabilitado: t || _testando,
            aoClicar: _testar,
            largura: TamanhosConfiguracoes.botaoTestandoTestandoTestar.largura,
            altura: TamanhosConfiguracoes.botaoTestandoTestandoTestar.altura,
            idLayout: 'TamanhosConfiguracoes.botaoTestandoTestandoTestar',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.20',
      ),
      lin(_edicao.botoes(), idLayout: 'Grupo.config.lin.21'),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Ambiente e numeração
// ------------------------------------------------------------------------------------------- //
/// Série e próximo número de DPS de um ambiente do prestador.
class _Numeracao {
  const _Numeracao(this.ambiente, this.serie, this.proximo);
  final String? ambiente;
  final String serie;
  final int? proximo;

  /// Na hora no modo normal; no Modo Cliente, um Future com as duas leituras em paralelo.
  static FutureOr<_Numeracao> ler(String prestador, String? ambiente) {
    if (prestador.isEmpty) return _Numeracao(ambiente, '', null);
    final args = {'prestador': prestador, 'ambiente': ambiente};
    return emSeguida(
      agoraJuntas([
        agora<String>('cadastro.get_serie', args),
        agora<int>('cadastro.get_proximo_dps', args),
      ]),
      (List<Object?> lidos) =>
          _Numeracao(ambiente, lidos[0] as String, lidos[1] as int),
    );
  }
}

class _CartaoAmbiente extends _Cartao {
  _CartaoAmbiente(super.pai, _Numeracao lida) {
    _ambienteGravado = lida.ambiente;
    _amb = Suspensa(opcoes: _opcoesAmbiente)..por(lida.ambiente);
    _mostrar(lida);
    travas.add(_desistir);
  }

  late final Suspensa _amb;
  final _serie = TextEditingController();
  final _focoSerie = FocusNode();
  final _prox = TextEditingController();
  int? _proximoVisto;

  /// O ambiente gravado quando o cartão foi lido ou salvo pela última vez.
  String? _ambienteGravado;

  /// Cada leitura de série/numeração ganha um número: só a mais nova vale.
  int _leitura = 0;
  bool _salvando = false;

  // Os campos começam TRAVADOS; o botão Editar (senha nível 3) libera a edição.
  bool _travado = true;

  @override
  void descartar() {
    _serie.dispose();
    _prox.dispose();
    _focoSerie.dispose();
    _amb.dispose();
    super.descartar();
  }

  /// O ambiente em que esta tela está. No modo cliente, o deste computador (ou o fixado pelo
  /// servidor); no normal, o gravado no prestador.
  static FutureOr<String?> ambienteGravado(App app, String prestador) =>
      prestador.isEmpty
      ? null
      : Nucleo.modoCliente
      ? app.ambiente
      : agora<String>('cadastro.get_ambiente', {'prestador': prestador});

  void _mostrar(_Numeracao n) {
    _serie.text = n.serie;
    _proximoVisto = n.proximo;
    _prox.text = n.proximo == null ? '' : '${n.proximo}';
  }

  /// Relê a série e o próximo número do ambiente gravado (fora da edição).
  void reler() {
    if (_travado && !_salvando) unawaited(_carregar(_amb.valor));
  }

  /// Puxa a série/numeração do ambiente selecionado (antes de salvar).
  Future<void> _carregar(String? ambiente) async {
    final leitura = ++_leitura;
    final prestador = app.prestador;
    _Numeracao lida;
    try {
      final v = _Numeracao.ler(prestador, ambiente);
      lida = v is Future<_Numeracao> ? await v : v;
    } catch (e) {
      if (_vivo && leitura == _leitura) {
        app.toast('Não foi possível ler a série e a numeração: $e', erro: true);
      }
      return;
    }
    if (!_vivo || leitura != _leitura || app.prestador != prestador) return;
    _mostrar(lida);
    redesenhar();
  }

  void _destravar() {
    if (app.prestador.isEmpty) return;
    registrar(
      'Edição de ambiente/numeração liberada (prestador=${app.prestador})',
    );
    _travado = false;
    redesenhar(); // o foco fica onde estava (ver _Edicao.focar)
  }

  Future<void> _salvar() async {
    if (app.prestador.isEmpty || _salvando) return;
    final prestador = app.prestador;
    final ambiente = _amb.valor ?? ambProducao;
    final serie = _serie.text;
    // O número é conferido ANTES de gravar a série: com ele inválido, a série já teria
    // sido salva quando o erro aparecesse (salvamento pela metade).
    final digitos = soDigitos(_prox.text);
    final prox = digitos.isEmpty ? BigInt.zero : BigInt.parse(digitos);
    if (prox < BigInt.one || !prox.isValidInt) {
      app.toast('Informe um próximo número de DPS válido.', erro: true);
      return;
    }
    _salvando = true;
    redesenhar();
    try {
      await agora<Object?>('cadastro.salvar_numeracao', {
        'prestador': prestador,
        'ambiente': ambiente,
        'serie': serie,
        'proximo': prox.toInt(),
        'proximo_visto': _proximoVisto,
      });
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    } finally {
      _salvando = false;
      redesenhar();
    }
    registrar(
      'Ambiente/numeração salvos (prestador=$prestador ambiente=$ambiente '
      'série=$serie próx=$prox)',
    );
    if (!_vivo || app.prestador != prestador) return;
    _proximoVisto = prox.toInt();
    _ambienteGravado = ambiente;
    if (Nucleo.modoCliente) {
      // O ambiente vale só para este computador; série e número ficam no servidor.
      try {
        Preferencias.gravarJa('ambiente.$prestador', ambiente);
      } catch (e) {
        app.toast('Não foi possível guardar o ambiente neste computador: $e', erro: true);
      }
      app.ambiente = ambiente;
    } else {
      app.ambiente = ambiente;
      try {
        app.ambiente = await agora<String>('cadastro.get_ambiente', {
          'prestador': prestador,
        });
      } catch (e) {
        registrar('Falha ao reler o ambiente gravado: $e', nivel: 'warning');
      }
      if (!_vivo || app.prestador != prestador) return;
      _ambienteGravado = app.ambiente;
    }
    app.toast('Ambiente (${ambRotulos[ambiente]}), série e numeração salvos.');
    _travado = true; // volta a travar após salvar
    redesenhar();
    app.atualizar(); // a faixa do ambiente fica fora deste cartão
  }

  /// Confere a numeração do ambiente escolhido com as notas do Cofre, sem mudar nada, e mostra
  /// o resultado. Os números só voltam se o usuário confirmar na janela.
  void _conferirNumeracao() {
    if (app.prestador.isEmpty) return;
    final prestador = app.prestador;
    final ambiente = _amb.valor ?? ambProducao;
    final h = app.toastProgresso('Conferindo a numeração com o Cofre…');
    app.emSegundoPlano(() async {
      try {
        final r = await chamar<Map<String, dynamic>>('emissao.conferir_numeracao', {
          'prestador': prestador,
          'ambiente': ambiente,
          'aplicar': false,
        });
        app.toastFim(h, 'Numeração conferida com o Cofre.');
        if (_vivo && prestador == app.prestador) {
          _mostrarConferencia(prestador, ambiente, r);
        }
      } catch (e) {
        app.toastFim(h, '$e', erro: true);
      }
    });
  }

  void _mostrarConferencia(
    String prestador,
    String ambiente,
    Map<String, dynamic> r,
  ) {
    void ajustar() {
      final h = app.toastProgresso('Ajustando a numeração…');
      app.emSegundoPlano(() async {
        try {
          final feito = await chamar<Map<String, dynamic>>(
            'emissao.conferir_numeracao',
            {'prestador': prestador, 'ambiente': ambiente, 'aplicar': true},
          );
          registrar(
            'Numeração conferida com o Cofre e ajustada (prestador=$prestador '
            'ambiente=$ambiente devolvidos=${feito['quantidade_devolvida']})',
          );
          final voltaram = (feito['quantidade_devolvida'] as num?)?.toInt() ?? 0;
          final volta = switch (voltaram) {
            0 => '',
            1 => ' 1 número volta a ser usado.',
            _ => ' $voltaram números voltam a ser usados.',
          };
          app.toastFim(h, 'Numeração ajustada.$volta Próxima DPS: ${feito['proximo_depois']}.');
          if (_vivo && _travado && prestador == app.prestador) {
            await _carregar(_amb.valor ?? ambProducao);
          }
        } catch (e) {
          app.toastFim(h, '$e', erro: true);
        }
      });
    }

    app.mostrarDialogo(
      janelaNumeracao(
        app,
        r,
        ambiente: ambiente,
        aoAjustar: ajustar,
        impedido: app.ambienteFixo ? _ambienteFixo : null,
      ),
    );
  }

  /// Sai da edição SEM salvar (troca de aba/tela ou Esc): os campos voltam ao que está
  /// gravado e travam. True se havia edição aberta.
  bool _desistir() {
    if (_travado) return false;
    final gravado = _ambienteGravado;
    _amb.por(gravado);
    _amb.avisar();
    unawaited(_carregar(gravado));
    _travado = true;
    redesenhar();
    return true;
  }

  @override
  Widget construir(BuildContext context) {
    final t = _travado;
    final bloqueado = t || _salvando;
    final fixo = app.ambienteFixo;
    return _moldura([
      _tituloCartao('Ambiente e numeração'),
      _nota(
        'Cada ambiente tem a própria série e numeração. Para alterar, clique em Editar. '
        'Trocar o ambiente carrega os valores correspondentes.',
      ),
      if (Nucleo.modoCliente)
        _nota(
          fixo
              ? '$_ambienteFixo Para mudar, o administrador libera a opção no servidor.'
              : 'O ambiente vale só para este computador. A série e a numeração de cada '
                    'ambiente são do prestador, no servidor: ele reserva cada número na hora '
                    'da emissão, sem repetir entre os computadores.',
        ),
      lin(
        [
          ListaSuspensa(
            estado: _amb,
            rotulo: 'Ambiente',
            largura: TamanhosConfiguracoes.campoAmbiente2.largura!,
            desabilitado: bloqueado,
            aoSelecionar: (v) {
              unawaited(_carregar(v ?? ambProducao));
              redesenhar();
            },
            altura: TamanhosConfiguracoes.campoAmbiente2.altura,
            idLayout: 'TamanhosConfiguracoes.campoAmbiente2',
          ),
          CampoTexto(
            controle: _serie,
            foco: _focoSerie,
            rotulo: 'Série',
            largura: TamanhosConfiguracoes.campoSerie.largura,
            desabilitado: bloqueado,
            altura: TamanhosConfiguracoes.campoSerie.altura,
            idLayout: 'TamanhosConfiguracoes.campoSerie',
          ),
          CampoTexto(
            controle: _prox,
            rotulo: 'Próximo nº DPS',
            largura: TamanhosConfiguracoes.campoProximoNoDPS.largura,
            desabilitado: bloqueado,
            altura: TamanhosConfiguracoes.campoProximoNoDPS.altura,
            idLayout: 'TamanhosConfiguracoes.campoProximoNoDPS',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.22',
      ),
      Tx(
        'Alterar a numeração pode causar rejeição por duplicidade na SEFIN. Use com cuidado.',
        tam: Letra.apoio,
        cor: Colors.orange.shade800,
        largura: TamanhosConfiguracoes
            .rotuloAlterarANumeracaoPodeCausarRejeicaoPorDuplicidade
            .largura,
        altura: TamanhosConfiguracoes
            .rotuloAlterarANumeracaoPodeCausarRejeicaoPorDuplicidade
            .altura,
        idLayout:
            'TamanhosConfiguracoes.rotuloAlterarANumeracaoPodeCausarRejeicaoPorDuplicidade',
      ),
      lin([
        if (t)
          Botao.contorno(
            'Editar',
            icone: Icones.editar,
            desabilitado: app.prestador.isEmpty || fixo,
            dica: fixo ? _ambienteFixo : null,
            aoClicar: () => app.exigirPermissao('config.ambiente', _destravar),
            largura: TamanhosConfiguracoes.botaoEditar2.largura,
            altura: TamanhosConfiguracoes.botaoEditar2.altura,
            idLayout: 'TamanhosConfiguracoes.botaoEditar2',
          )
        else
          Botao(
            'Salvar ambiente e numeração',
            icone: Icons.save,
            desabilitado: _salvando,
            aoClicar: _salvar,
            largura:
                TamanhosConfiguracoes.botaoSalvarAmbienteENumeracao.largura,
            altura: TamanhosConfiguracoes.botaoSalvarAmbienteENumeracao.altura,
            idLayout: 'TamanhosConfiguracoes.botaoSalvarAmbienteENumeracao',
          ),
        if (t)
          Botao.contorno(
            'Conferir numeração',
            icone: Icons.fact_check_outlined,
            desabilitado: app.prestador.isEmpty,
            dica:
                'Confere a numeração com as notas do Cofre e devolve os números que não '
                'viraram nota.',
            aoClicar: () =>
                app.exigirPermissao('config.ambiente', _conferirNumeracao),
            largura: TamanhosConfiguracoes.botaoConferirNumeracao.largura,
            altura: TamanhosConfiguracoes.botaoConferirNumeracao.altura,
            idLayout: 'TamanhosConfiguracoes.botaoConferirNumeracao',
          ),
      ], idLayout: 'Grupo.config.lin.23'),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Geral › Emissão
class _CartaoEmissao extends _Cartao {
  _CartaoEmissao(super.pai, Map<String, dynamic> cfg) {
    _ativo = cfg['ativo'] as bool;
    _quantidade = cfg['quantidade'] as int;
    _unidade = cfg['unidade'] as String;
    _definirPeriodo(cfg['periodo'] as String);
    _edicao = _Edicao(
      this,
      permissao: 'config.emissao',
      titulo: 'Emissão em lote',
      valores: [
        _Valor(() => _ativo, (v) => _ativo = v as bool),
        _Valor(() => _ultimoPeriodo, (v) => _definirPeriodo(v as String)),
        _Valor(() => _quantidade, (v) => _quantidade = v as int),
        _Valor(() => _unidade, (v) => _unidade = v as String),
      ],
      salvar: () async {
        try {
          await agora<Object?>('lotes.salvar_aviso', {
            'config': {
              'ativo': _ativo,
              'periodo': _ultimoPeriodo,
              'quantidade': _quantidade,
              'unidade': _unidade,
            },
          });
          app.toast('Configuração de emissão em lote salva.');
          return true;
        } catch (e) {
          app.toast('$e', erro: true);
          return false;
        }
      },
    );
  }

  final _periodo = Suspensa();
  static const _unidades = {
    'hora': ('Hora', 'horas'),
    'dia': ('Dia', 'dias'),
    'semana': ('Semana', 'semanas'),
    'mes': ('Mês', 'meses'),
  };
  late bool _ativo;
  late int _quantidade;
  late String _unidade;
  late String _ultimoPeriodo;
  late final _Edicao _edicao;

  @override
  void descartar() {
    _periodo.dispose();
    super.descartar();
  }

  void _definirPeriodo(String valor) {
    final (singular, plural) = _unidades[_unidade]!;
    final intervalo =
        '$_quantidade ${_quantidade == 1 ? singular.toLowerCase() : plural}';
    _ultimoPeriodo = valor;
    _periodo.opcoes = [
      const Opcao('dia', '1 dia'),
      const Opcao('semana', '1 semana'),
      const Opcao('mes', '1 mês'),
      valor == 'custom'
          ? Opcao('custom', intervalo, naLista: 'Personalizado · $intervalo')
          : const Opcao('custom', 'Personalizado'),
    ];
    _periodo.por(valor);
    _periodo.avisar();
  }

  void _personalizar() {
    late final Dialogo d;
    late final TextEditingController quantidade;
    late final Suspensa unidade;
    d = Dialogo(
      titulo: (_) => textoTitulo('Intervalo personalizado'),
      largura: 340,
      conteudo: (_) => lin([
        CampoTexto(
          controle: quantidade,
          rotulo: 'Quantidade',
          largura: 115,
          maximo: 2,
          ocultarContador: true,
          mascara: soDigitos,
          aoMudar: (_) => d.atualizar(), idLayout: 'Campo.config.quantidade',
        ),
        ListaSuspensa(
          estado: unidade,
          rotulo: 'Unidade',
          largura: 165,
          buscar: false,
          idLayout: 'Config.emissao.listaUnidade',
        ),
      ], quebra: true),
      acoes: (_) => [
        Botao.texto('Cancelar', aoClicar: () => app.fecharEsta(d), idLayout: 'Config.emissao.botaoCancelar'),
        Botao(
          'Confirmar',
          desabilitado: (int.tryParse(quantidade.text) ?? 0) < 1,
          aoClicar: () {
            if (!_edicao.travado) {
              _quantidade = int.parse(quantidade.text);
              _unidade = unidade.valor!;
              _definirPeriodo('custom');
              redesenhar();
            }
            app.fecharEsta(d);
          },
          idLayout: 'Config.emissao.botaoConfirmar',
        ),
      ],
    );
    quantidade = d.texto('$_quantidade');
    unidade = d.suspensa(
      valor: _unidade,
      opcoes: [for (final u in _unidades.entries) Opcao(u.key, u.value.$1)],
    );
    app.mostrarDialogo(d);
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Emissão em lote'),
    Marcar(
      rente: true,
      valor: _ativo,
      filhoRotulo: Flexible(
        child: Tx(
          'Alertar e solicitar confirmação quando um mesmo lote já foi transmitido no intervalo de',
          tema: (_) => PadraoControles.rotulo,
          idLayout: 'Texto.config.alertarESolicitarConfirmacaoQuando',
        ),
      ),
      desabilitado: _edicao.travado,
      aoMudar: (v) {
        _ativo = v == true;
        redesenhar();
      },
      idLayout: 'Config.emissao.marcarAvisoRepeticao',
    ),
    ListaSuspensa(
      estado: _periodo,
      rotulo: 'Intervalo',
      largura: 190,
      desabilitado: _edicao.travado || !_ativo,
      buscar: false,
      aoSelecionar: (v) {
        if (v == 'custom') {
          _definirPeriodo(_ultimoPeriodo);
          _personalizar();
        } else if (v != null) {
          _definirPeriodo(v);
        }
        redesenhar();
      },
      idLayout: 'Config.emissao.listaIntervalo',
    ),
    lin(_edicao.botoes()),
  ]);
}

// Geral › Cofre: sincronização
// ------------------------------------------------------------------------------------------- //
class _CartaoSincronizacao extends _Cartao {
  _CartaoSincronizacao(
    super.pai,
    Map<String, dynamic> cfg,
    List<num> intervalos,
    this._ultima,
  ) {
    _lida = cfg;
    _ddAmb = Suspensa(
      opcoes: const [
        Opcao('atual', 'Somente o ambiente em uso'),
        Opcao('ambos', 'Produção e homologação'),
      ],
    )..por(cfg['ambientes'] as String?);
    _auto = cfg['automatica'] == true;
    _ddInt = Suspensa(
      opcoes: [
        for (final m in intervalos)
          Opcao('${m.toInt()}', intervaloTexto(m.toInt())),
      ],
    )..por('${cfg['intervalo']}');
    _edicao = _Edicao(
      this,
      permissao: 'config.sincronizacao',
      titulo: 'Sincronização do Cofre',
      salvar: _salvar,
      valores: [
        _lista(_ddAmb),
        _Valor(() => _auto, (v) => _auto = v as bool),
        _lista(_ddInt),
      ],
    );
    _situacao();
  }

  late final Suspensa _ddAmb, _ddInt;
  late final _Edicao _edicao;
  late bool _auto;
  String _texto = '';

  /// A configuração lida ao abrir (vale enquanto o programa não tem a sua cópia em autoCfg).
  late Map<String, dynamic> _lida;

  /// Última rodada automática feita pelo servidor (Modo Cliente), em segundos; null sem leitura.
  final num? _ultima;

  @override
  void descartar() {
    _ddAmb.dispose();
    _ddInt.dispose();
    super.descartar();
  }

  void _situacao() {
    final atual = app.autoCfg.isNotEmpty ? app.autoCfg : _lida;
    final est = app.autoEstado;
    if (atual['automatica'] != true) {
      _texto = 'Sincronização automática desligada.';
      return;
    }
    if (Nucleo.modoCliente) {
      // A rodada é do servidor: só ele sabe quando foi a última.
      final partes = [
        'Automática ligada, a cada ${intervaloTexto((atual['intervalo'] as num).toInt())}, feita pelo servidor.',
      ];
      final ultima = _ultima?.toDouble() ?? 0;
      if (ultima > 0) {
        final quando = DateTime.fromMillisecondsSinceEpoch((ultima * 1000).toInt());
        String z(int x) => x.toString().padLeft(2, '0');
        partes.add(
          'Última rodada: ${z(quando.day)}/${z(quando.month)} às ${z(quando.hour)}:${z(quando.minute)}.',
        );
      }
      _texto = partes.join(' ');
      return;
    }
    final partes = [
      'Automática ligada, a cada ${intervaloTexto((atual['intervalo'] as num).toInt())}.',
    ];
    final ultima = (est['texto'] as String?) ?? '';
    if (ultima.isNotEmpty) partes.add('Última rodada — $ultima');
    try {
      final agora = DateTime.now().millisecondsSinceEpoch / 1000;
      final prox = DateTime.fromMillisecondsSinceEpoch(
        (math.max(app.cofreProxima!(), agora) * 1000).toInt(),
      );
      String z(int x) => x.toString().padLeft(2, '0');
      partes.add('Próxima: por volta de ${z(prox.hour)}:${z(prox.minute)}.');
    } catch (_) {}
    _texto = partes.join(' ');
  }

  Future<bool> _salvar() async {
    Map<String, dynamic> novo;
    try {
      novo = await agoraMapa('cofre.salvar_config', {
        'cfg': {
          'ambientes': _ddAmb.valor ?? 'atual',
          'automatica': _auto,
          'prestadores': 'todos',
          'intervalo': int.tryParse(_ddInt.valor ?? '') ?? 60,
        },
      });
    } catch (e) {
      app.toast('Não foi possível gravar: $e', erro: true);
      return false;
    }
    final ligou =
        novo['automatica'] == true && app.autoCfg['automatica'] != true;
    app.autoCfg = novo;
    final est = app.autoEstado;
    est['falhas'] = 0;
    est['tentar_em'] = 0.0;
    if (ligou) {
      // acabou de ligar: 1ª rodada já
      est['tentar_em'] = DateTime.now().millisecondsSinceEpoch / 1000 + 5;
    }
    registrar('Sincronização do Cofre: ${_repr(novo)}');
    app.toast(
      'Sincronização do Cofre salva.'
      '${ligou ? ' Ativada para todos os prestadores.' : ''}',
    );
    _situacao();
    redesenhar();
    app.cofreAtualizarSituacao?.call();
    return true;
  }

  @override
  Widget construir(BuildContext context) {
    final t = _edicao.travado;
    return _moldura([
      _tituloCartao('Sincronização do Cofre'),
      _nota(
        'Quais ambientes o Cofre consulta no ADN — vale para o botão Sincronizar e '
        'para a sincronização automática.',
      ),
      lin(
        [
          ListaSuspensa(
            estado: _ddAmb,
            rotulo: 'Ambientes',
            largura: TamanhosConfiguracoes.campoAmbientes.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoAmbientes.altura,
            idLayout: 'TamanhosConfiguracoes.campoAmbientes',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.24',
      ),
      divisor(),
      lin(
        [
          Marcar(
            idLayout: 'Checkbox.config.3',
            compacto: true,
            valor: _auto,
            rotulo: 'Sincronizar o Cofre automaticamente',
            desabilitado: t,
            aoMudar: (v) {
              _auto = v ?? false;
              redesenhar();
            },
          ),
          ListaSuspensa(
            estado: _ddInt,
            rotulo: 'Intervalo',
            largura: TamanhosConfiguracoes.campoIntervalo.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoIntervalo.altura,
            idLayout: 'TamanhosConfiguracoes.campoIntervalo',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.25',
      ),
      _nota(
        Nucleo.modoCliente
            ? 'O servidor busca sozinho as notas novas para todos os computadores, mesmo com o '
                  'Baiacu fechado aqui. Ele começa depois que alguém entra no servidor pela '
                  'primeira vez desde que o servidor foi ligado. Sem internet, tenta de novo em 5, '
                  '10, 20 e 40 minutos.'
            : 'Com o programa aberto, o Cofre busca sozinho as notas novas, sem anel nem '
                  'janela: só avisa quando chega alguma. Sem internet, tenta de novo em 5, 10, '
                  '20 e 40 minutos e nada fica gravado pela metade.',
      ),
      _nota(
        'A sincronização automática abrange todos os prestadores com certificado. '
        'O botão Sincronizar consulta apenas o prestador em uso.',
      ),
      if (Nucleo.modoCliente)
        _nota(
          app.sincronizacaoManual
              ? 'O botão Sincronizar do Cofre continua disponível: o servidor não repete uma '
                    'consulta ao ADN feita há menos de 1 minuto para o mesmo prestador.'
              : 'O servidor desativou o botão Sincronizar nos computadores: as notas chegam '
                    'pela sincronização automática do servidor.',
        ),
      _nota(_texto),
      lin(
        _edicao.botoes(
          bloqueio: Nucleo.modoCliente ? _configuradoNoServidor : null,
        ),
        idLayout: 'Grupo.config.lin.26',
      ),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Geral › Backup: proteção do banco de notas
// ------------------------------------------------------------------------------------------- //
class _CartaoProtecao extends _Cartao {
  _CartaoProtecao(super.pai, Map<String, dynamic> sp) {
    _situacao(sp);
  }

  String _texto = '';
  bool _ocupado = false;

  void _situacao(Map<String, dynamic> sp) {
    final banco = (sp['banco_mb'] as num?) ?? 0;
    if (banco == 0) {
      _texto =
          'O banco de notas ainda não foi criado (abra o Cofre e sincronize).';
      return;
    }
    final copiaEm = (sp['copia_em'] as String?) ?? '';
    final copia = (sp['copia_mb'] as num?) ?? 0;
    _texto =
        'Banco de notas: ${tamanhoArquivo(banco * 1048576)}. '
        '${copiaEm.isNotEmpty ? 'Cópia de segurança de ${dataHora(copiaEm)} (${tamanhoArquivo(copia * 1048576)}).' : 'Ainda sem cópia de segurança.'}';
  }

  void _conferir() {
    if (!app.temPermissao('config.protecao')) {
      app.exigirPermissao('config.protecao', _conferir);
      return;
    }
    _ocupado = true;
    redesenhar();
    final h = app.toastProgresso('Conferindo o banco de notas…');
    app.emSegundoPlano(() async {
      try {
        final estado = await chamar<String>('cofre.verificar');
        if (estado == 'ok') {
          await chamar<Object?>('cofre.copiar_seguranca', {'forcar': true});
          app.toastFim(
            h,
            'Banco de notas conferido (sem problemas) e cópia de segurança refeita.',
          );
        } else if (estado.startsWith('indisponível: ')) {
          app.toastFim(
            h,
            'O banco de notas está em uso agora; tente de novo em instantes.',
            erro: true,
          );
        } else {
          app.toastFim(
            h,
            'O banco de notas tem um problema; iniciando a recuperação.',
            erro: true,
          );
          await app.cofreCuidar?.call();
        }
      } catch (e) {
        registrar('Falha ao conferir o banco de notas: $e', nivel: 'error');
        app.toastFim(
          h,
          'Não foi possível conferir o banco de notas: $e',
          erro: true,
        );
      }
      _ocupado = false;
      if (_vivo) {
        try {
          _situacao(await agoraMapa('cofre.situacao_protecao'));
        } catch (e) {
          registrar('Falha ao reler a situação do banco de notas: $e', nivel: 'warning');
        }
      }
      redesenhar();
    });
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Proteção do banco de notas'),
    _nota(
      'O Cofre grava cada lote por inteiro ou não grava nada: queda de internet, '
      'travamento ou falta de luz no meio não estragam o banco. Uma vez por sessão '
      'o arquivo é conferido e, no máximo uma vez por dia, uma cópia de segurança '
      'é refeita ao lado dele (database/notas.db.bak). Se o banco sumir ou estragar, a '
      'cópia volta sozinha e a sincronização seguinte traz o que faltar.',
    ),
    _nota(_texto),
    lin([
      Botao.contorno(
        'Conferir e copiar agora',
        icone: Icons.verified_outlined,
        desabilitado: _ocupado || Nucleo.modoCliente,
        dica: Nucleo.modoCliente ? _soNoServidor : null,
        aoClicar: () => app.exigirPermissao('config.protecao', _conferir),
        largura: TamanhosConfiguracoes.botaoConferirECopiarAgora.largura,
        altura: TamanhosConfiguracoes.botaoConferirECopiarAgora.altura,
        idLayout: 'TamanhosConfiguracoes.botaoConferirECopiarAgora',
      ),
    ], idLayout: 'Grupo.config.lin.27'),
  ]);
}

// ------------------------------------------------------------------------------------------- //
// Outros › PDF: preferência que vale na hora
// ------------------------------------------------------------------------------------------- //
class _CartaoPdf extends _Cartao {
  _CartaoPdf(super.pai) : _marcado = pai.app.pdfNativo;

  bool _marcado;

  void _mudou(bool? v) {
    if (!app.temPermissao('config.pdf')) {
      app.exigirPermissao('config.pdf', () => _mudou(v));
      return;
    }
    final marcado = v ?? false;
    _marcado = marcado;
    try {
      Preferencias.gravarJa(
        _metaPdfNativo,
        marcado ? '1' : '0',
        prestador: app.prestador,
      );
    } catch (e) {
      _marcado = app.pdfNativo; // não gravou: volta ao que vale
      redesenhar();
      app.toast('Não foi possível gravar a preferência: $e', erro: true);
      return;
    }
    app.pdfNativo = marcado;
    redesenhar();
    app.toast(
      marcado
          ? 'As DANFSe passam a abrir no leitor que vem com o programa.'
          : 'As DANFSe passam a abrir no leitor de PDF padrão do Windows.',
    );
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Leitor de PDF'),
    Marcar(
      idLayout: 'Checkbox.config.4',
      valor: _marcado,
      rotulo: 'Usar leitor PDF nativo',
      aoMudar: _mudou,
    ),
    _nota(
      'Marcado: a DANFSe abre no leitor que vem com o programa (tela cheia, sem '
      'instalar nada). Desmarcado: abre no leitor de PDF padrão do Windows. '
      '${Nucleo.modoCliente ? 'Vale na hora, só neste computador.' : 'Vale na hora, para todos os usuários.'}',
    ),
  ]);
}

// ------------------------------------------------------------------------------------------- //
// Personalização: cores do fundo e dos cartões, com prévia ao vivo
// ------------------------------------------------------------------------------------------- //
/// Um seletor de cor: amostra, três barras (matiz, intensidade, claridade) e o código.
class _Seletor {
  _Seletor(this.dono, this.chave, this.titulo, this.dica) {
    arco = [
      for (var h = 0; h <= 360; h += 30)
        corHex(
          ja<String>('aparencia.de_hsv', {
            'matiz': h.toDouble(),
            'intensidade': 0.45,
            'claridade': 1.0,
          }),
        ),
    ];
    definir(dono.cor[chave]!);
  }

  final _CartaoPersonalizacao dono;
  final String chave;
  final String titulo;
  final String dica;
  late final List<Color> arco;
  double matiz = 0, intensidade = 0, claridade = 100;
  String tMatiz = '', tInt = '', tCla = '';
  final hex = TextEditingController();

  void descartar() => hex.dispose();

  (double, double, double) _hsv(String c) {
    final l = ja<List>('aparencia.hsv', {'cor': c}).cast<num>();
    return (l[0].toDouble(), l[1].toDouble(), l[2].toDouble());
  }

  void _rotulos() {
    final (_, s, v) = _hsv(dono.cor[chave]!);
    tMatiz = '${_arredPar(matiz).toStringAsFixed(0)}°';
    tInt = '${(s * 100).toStringAsFixed(1)}%'.replaceAll('.', ',');
    tCla = '${(v * 100).toStringAsFixed(0)}%';
  }

  void _paraControles(String c) {
    final (h, s, v) = _hsv(c);
    // branco/cinza não têm matiz: o controle fica onde estava
    if (s > 0.004) matiz = _arredPar(h);
    // Intensidade em escala quadrática: mais curso na faixa dos tons suaves.
    intensidade = math.min(
      100.0,
      100 * math.sqrt(math.min(s, dono.sMax) / dono.sMax),
    );
    claridade = (100 * (v - dono.vMin) / (1 - dono.vMin)).clamp(0.0, 100.0);
  }

  void definir(String c, {bool mexerControles = true}) {
    dono.cor[chave] = c;
    hex.text = c;
    if (mexerControles) _paraControles(c);
    _rotulos();
  }

  void _arrastou() {
    definir(
      ja<String>('aparencia.de_hsv', {
        'matiz': matiz,
        'intensidade': dono.sMax * math.pow(intensidade / 100, 2),
        'claridade': dono.vMin + (1 - dono.vMin) * claridade / 100,
      }),
      mexerControles: false,
    );
    dono.pintarLeve(chave);
    dono.erro = '';
    dono.redesenhar(); // só o que é leve: o arrasto não espera por nada
  }

  void _digitou() {
    if (hex.text.trim().toUpperCase() == dono.cor[chave]) return;
    String c;
    try {
      c = ja<String>('aparencia.validar', {'cor': hex.text});
    } catch (e) {
      // O campo volta à cor em uso: texto inválido parado ali seria tomado por valor salvo
      // (e reclamado de novo a cada perda de foco).
      dono.erro = '$e';
      hex.text = dono.cor[chave]!;
      dono.redesenhar();
      return;
    }
    dono.erro = '';
    definir(c);
    dono.pintarLeve(chave);
    dono.redesenhar();
    dono.aplicarTema();
  }

  Widget construir(BuildContext context) {
    final t = !dono.aberto || travado(context);
    final esquema = Theme.of(context).colorScheme;

    Widget barra(
      String rotulo,
      double valor,
      double maximo,
      ValueChanged<double> aoMudar, {
      bool transparente = false,
    }) => Slider(
      autofocus: false,
      value: valor.clamp(0, maximo),
      min: 0,
      max: maximo,
      // Trilha transparente: quem aparece é a barra de trás (arco-íris).
      activeColor: transparente ? Colors.transparent : null,
      inactiveColor: transparente ? Colors.transparent : null,
      thumbColor: transparente ? esquema.primary : null,
      onChanged: t
          ? null
          : (v) {
              aoMudar(v);
              _arrastou();
            },
      onChangeStart: t ? null : (_) {},
      // soltou: o tema acompanha. O Slider é do Material: sem a linha, a trilha só via
      // "clique em área sem texto".
      onChangeEnd: t
          ? null
          : (v) {
              final texto = rotulo == 'Matiz'
                  ? '${v.round()}°'
                  : '${v.toStringAsFixed(1).replaceAll('.', ',')}%';
              Trilha.acao(context, 'ajustou "$rotulo" de "$titulo" para $texto');
              dono.aplicarTema();
            },
    );

    Widget linha(String rotulo, Widget controle, String valor) => lin(
      [
        Tx(
          rotulo,
          tam: Letra.apoio,
          largura: TamanhosConfiguracoes.rotuloRotulo.largura,
          altura: TamanhosConfiguracoes.rotuloRotulo.altura,
          idLayout: 'TamanhosConfiguracoes.rotuloRotulo:$chave:$rotulo',
        ),
        Expanded(child: controle),
        Tx(
          valor,
          tam: Letra.apoio,
          largura: TamanhosConfiguracoes.rotuloValor.largura,
          alinhar: TextAlign.right,
          altura: TamanhosConfiguracoes.rotuloValor.altura,
          idLayout: 'TamanhosConfiguracoes.rotuloValor:$chave:$rotulo',
        ),
      ],
      espaco: 0,
      altura: 36,
      idLayout: 'Grupo.config.lin.28:$chave:$rotulo',
    );

    // Travada, a barra da matiz perde o arco-íris: tudo cinza = nada editável.
    final travada = !dono.aberto;
    final barraMatiz = Ct(
      altura: 6,
      raio: BorderRadius.circular(3),
      cor: travada ? Colors.grey.shade400 : null,
      gradiente: travada ? null : LinearGradient(colors: arco),
    );

    // expand: os dois seletores dividem a largura do cartão — barras o mais longas possível
    // (ajuste fino), sempre lado a lado.
    return Expanded(
      child: Ct(
        padding: const EdgeInsets.all(14),
        raio: BorderRadius.circular(12),
        borda: Border.all(color: esquema.outlineVariant, width: 1),
        child: col(
          [
            lin(
              [
                Ct(
                  largura: 34,
                  altura: 34,
                  raio: BorderRadius.circular(8),
                  cor: corHex(dono.cor[chave]!),
                  borda: Border.all(color: Colors.grey.shade500, width: 1),
                ),
                col(
                  [
                    Tx(
                      titulo,
                      peso: FontWeight.w600,
                      largura: TamanhosConfiguracoes.rotuloTitulo.largura,
                      altura: TamanhosConfiguracoes.rotuloTitulo.altura,
                      idLayout: 'TamanhosConfiguracoes.rotuloTitulo:$chave',
                    ),
                    Tx(
                      dica,
                      tam: Letra.apoio,
                      cor: Colors.grey.shade700,
                      largura: TamanhosConfiguracoes.rotuloDica.largura,
                      altura: TamanhosConfiguracoes.rotuloDica.altura,
                      idLayout: 'TamanhosConfiguracoes.rotuloDica:$chave',
                    ),
                  ],
                  espaco: 0,
                  justa: true,
                  idLayout: 'Grupo.config.col.9:$chave',
                ),
              ],
              espaco: Medida.espacoEntreCampos,
              idLayout: 'Grupo.config.lin.29:$chave',
            ),
            linha(
              'Matiz',
              Stack(
                clipBehavior: Clip.hardEdge,
                children: [
                  Positioned(
                    left: 24,
                    right: 24,
                    top: 0,
                    bottom: 0,
                    child: Ct(alinhar: Alignment.center, child: barraMatiz),
                  ),
                  barra(
                    'Matiz',
                    matiz,
                    360,
                    (v) => matiz = v,
                    transparente: true,
                  ),
                ],
              ),
              tMatiz,
            ),
            linha(
              'Intensidade',
              barra('Intensidade', intensidade, 100, (v) => intensidade = v),
              tInt,
            ),
            linha(
              'Claridade',
              barra('Claridade', claridade, 100, (v) => claridade = v),
              tCla,
            ),
            CampoTexto(
              controle: hex,
              rotulo: 'Código',
              largura: TamanhosConfiguracoes.campoCodigo.largura,
              denso: true,
              desabilitado: !dono.aberto,
              aoEnviar: (_) => _digitou(),
              aoDesfocar: _digitou,
              altura: TamanhosConfiguracoes.campoCodigo.altura,
              idLayout: 'TamanhosConfiguracoes.campoCodigo:$chave',
            ),
          ],
          espaco: 6,
          justa: true,
          idLayout: 'Grupo.config.col.8:$chave',
        ),
      ),
    );
  }
}

class _CartaoPersonalizacao extends _Cartao {
  _CartaoPersonalizacao(super.pai) {
    // o que está gravado — é para onde se volta ao desistir
    salvo = {'fundo': aparenciaAtual.fundo, 'cartoes': aparenciaAtual.cartoes};
    cor = Map.of(salvo); // o que está na tela agora
    // Curso dos controles: mais estreito que o limite aceito no campo Código — a barra
    // inteira cobre só a faixa dos tons suaves, e por isso responde com calma.
    final limites = jaMapa('aparencia.limites');
    sMax = (limites['controle_intensidade_max'] as num).toDouble();
    vMin = (limites['controle_claridade_min'] as num).toDouble();
    _temas = [
      for (final t in ja<List>('aparencia.temas'))
        ((t as List)[0] as String, t[1] as String, t[2] as String),
    ];
    _fundo = _Seletor(
      this,
      'fundo',
      'Fundo geral',
      'Atrás de tudo: página, menu lateral e topo.',
    );
    _cartoesSel = _Seletor(
      this,
      'cartoes',
      'Cartões e janelas',
      'Painéis como este; janelas e menus saem um tom abaixo.',
    );
    travas.add(_descartar); // sair da aba/tela sem salvar descarta
  }

  late final Map<String, String> salvo;
  late final Map<String, String> cor;

  /// Os espinhos do baiacu saem e voltam ao entrar. É escolha de cada usuário (guardada neste
  /// computador) e, como as cores, só muda em Editar e só fica valendo depois de Salvar.
  late bool _animacaoLogin = _lerAnimacaoLogin();

  /// O que está marcado durante a edição; Cancelar volta ao gravado.
  bool _animacaoEditada = true;

  /// O aviso "AMBIENTE: PRODUÇÃO" na faixa do topo (o gravado está em [App.tarjaProducao]).
  bool _tarjaEditada = true;

  void _gravarTarja(bool mostrar) {
    try {
      Preferencias.gravarJa(
        chaveDoUsuario(metaTarjaProducao, app.usuario.id),
        mostrar ? '1' : '0',
      );
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    app.tarjaProducao = mostrar;
    registrar(
      'Aviso do ambiente de produção na faixa do topo ${mostrar ? 'à mostra' : 'escondido'} para '
      'o usuário #${app.usuario.id}',
    );
    app.tiqueCasca.value++;
  }

  bool _lerAnimacaoLogin() {
    try {
      final propria = Preferencias.lerJa(chaveAnimacaoLogin(app.usuario.id));
      if (propria.isNotEmpty) return propria != '0';
      return Preferencias.lerJa(metaAnimacaoLogin) != '0';
    } catch (_) {
      return true;
    }
  }

  void _gravarAnimacaoLogin(bool ligada) {
    try {
      Preferencias.gravarJa(
        chaveAnimacaoLogin(app.usuario.id),
        ligada ? '1' : '0',
      );
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    _animacaoLogin = ligada;
    registrar(
      'Animação do login ${ligada ? 'ligada' : 'desligada'} para o usuário #${app.usuario.id}',
    );
    redesenhar();
  }

  late final double sMax, vMin;
  late final List<(String, String, String)> _temas;
  late final _Seletor _fundo, _cartoesSel;
  bool aberto = false;
  String erro = '';

  /// Cor dos cartões em PRÉVIA, só neste cartão. Nulo = a do tema.
  String? _previaCartao;

  static const _opacoTravado = 0.38;

  @override
  void descartar() {
    _fundo.descartar();
    _cartoesSel.descartar();
    super.descartar();
  }

  // PRÉVIA EM DOIS TEMPOS. Enquanto uma barra é ARRASTADA só mudam elementos leves — o fundo
  // da página, o fundo DESTE cartão e os números: dezenas de eventos por segundo passam sem
  // engasgo. Trocar o TEMA (o que pinta janelas, menus e os outros cartões) redesenha o
  // programa inteiro; isso só é feito ao SOLTAR a barra (e na hora, em tema pronto ou código
  // digitado).
  void pintarLeve(String chave) {
    if (chave == 'fundo') {
      app.fundoPrevia.value = cor['fundo'];
    } else {
      _previaCartao = cor['cartoes'];
    }
  }

  void aplicarTema() {
    if (cor['fundo'] != aparenciaAtual.fundo ||
        cor['cartoes'] != aparenciaAtual.cartoes) {
      app.aplicarAparencia(cor['fundo']!, cor['cartoes']!);
    }
  }

  void _usar(String fundo, String cartoes) {
    erro = '';
    _fundo.definir(fundo);
    _cartoesSel.definir(cartoes);
    pintarLeve('fundo');
    pintarLeve('cartoes');
    redesenhar();
    aplicarTema();
  }

  void _destravar() {
    registrar('Edição da personalização (cores) liberada');
    _animacaoEditada = _animacaoLogin;
    _tarjaEditada = app.tarjaProducao;
    aberto = true;
    redesenhar();
  }

  /// Fecha a edição SEM salvar: a tela volta às cores gravadas. True se havia edição aberta
  /// (é o que o Esc quer saber).
  bool _descartar() {
    if (!aberto) return false;
    erro = '';
    _fundo.definir(salvo['fundo']!);
    _cartoesSel.definir(salvo['cartoes']!);
    pintarLeve('fundo');
    _previaCartao = null; // de volta à cor do tema
    aberto = false;
    redesenhar();
    aplicarTema();
    return true;
  }

  void _salvar() {
    try {
      final gravado = jaMapa('aparencia.salvar', {
        'fundo': cor['fundo'],
        'cartoes': cor['cartoes'],
      });
      salvo['fundo'] = gravado['fundo'] as String;
      salvo['cartoes'] = gravado['cartoes'] as String;
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    if (_animacaoEditada != _animacaoLogin) {
      _gravarAnimacaoLogin(_animacaoEditada);
    }
    if (_tarjaEditada != app.tarjaProducao) _gravarTarja(_tarjaEditada);
    registrar(
      'Personalização salva (fundo=${salvo['fundo']} cartões=${salvo['cartoes']})',
    );
    app.toast('Personalização salva.');
    erro = '';
    aplicarTema();
    _previaCartao = null; // o tema já está com a cor: o reforço local sai
    aberto = false;
    redesenhar();
  }

  Widget _chip(String nome, String fundo, String cartoes) => Ct(
    padding: const EdgeInsets.fromLTRB(8, 5, 12, 5),
    raio: BorderRadius.circular(20),
    cor: corHex(fundo),
    borda: Border.all(color: Colors.grey.shade400, width: 1),
    dica: '$fundo / $cartoes',
    aoClicar: () => _usar(fundo, cartoes),
    child: lin(
      [
        Ct(
          largura: 16,
          altura: 16,
          raio: BorderRadius.circular(8),
          cor: corHex(cartoes),
          borda: Border.all(color: Colors.grey.shade500, width: 1),
        ),
        Tx(
          nome,
          tam: Letra.apoio,
          largura: TamanhosConfiguracoes.rotuloNome.largura,
          altura: TamanhosConfiguracoes.rotuloNome.altura,
          idLayout: 'TamanhosConfiguracoes.rotuloNome',
        ),
      ],
      espaco: 6,
      justa: true,
      idLayout: 'Grupo.config.lin.30',
    ),
  );

  @override
  Widget construir(BuildContext context) {
    final t = !aberto;
    // Tudo o que se edita mora neste bloco: fora do modo de edição ele fica INTEIRO
    // acinzentado e inerte — de relance se vê que é preciso clicar em Editar.
    final corpo = AnimatedOpacity(
      opacity: t ? _opacoTravado : 1.0,
      duration: const Duration(milliseconds: 150),
      curve: Curves.linear,
      child: Travar(
        se: t,
        child: col(
          [
            Marcar(
              valor: t ? _animacaoLogin : _animacaoEditada,
              rotulo: 'Animação do baiacu ao entrar',
              dica: 'Vale só para o seu usuário, neste computador.',
              rente: true,
              desabilitado: t,
              aoMudar: (v) {
                _animacaoEditada = v ?? false;
                redesenhar();
              },
              idLayout: 'Checkbox.config.animacaoLogin',
            ),
            Marcar(
              valor: t ? app.tarjaProducao : _tarjaEditada,
              rotulo: 'Mostrar "AMBIENTE: PRODUÇÃO" na faixa do topo',
              dica: 'Desmarcada, a faixa fica fina e lisa, num tom mais escuro da cor do fundo. Vale só para o seu '
                  'usuário, neste computador. Em homologação o aviso aparece sempre.',
              rente: true,
              desabilitado: t,
              aoMudar: (v) {
                _tarjaEditada = v ?? false;
                redesenhar();
              },
              idLayout: 'Checkbox.config.tarjaProducao',
            ),
            Tx(
              'Temas prontos',
              tam: Letra.apoio,
              peso: FontWeight.w600,
              largura: TamanhosConfiguracoes.rotuloTemasProntos.largura,
              altura: TamanhosConfiguracoes.rotuloTemasProntos.altura,
              idLayout: 'TamanhosConfiguracoes.rotuloTemasProntos',
            ),
            lin(
              [
                for (final (nome, fundo, cartoes) in _temas)
                  _chip(nome, fundo, cartoes),
              ],
              quebra: true,
              espaco: Medida.espacoEntreCampos,
              espacoLinhas: 8,
              idLayout: 'Grupo.config.lin.31',
            ),
            Builder(
              builder: (context) => lin(
                [_fundo.construir(context), _cartoesSel.construir(context)],
                espaco: Medida.espacoEntreCampos,
                cruzado: CrossAxisAlignment.start,
                idLayout: 'Grupo.config.lin.32',
              ),
            ),
          ],
          espaco: 12,
          idLayout: 'Grupo.config.col.10',
        ),
      ),
    );
    final previa = _previaCartao;
    return cartao(
      recorte: Clip.antiAlias,
      Stack(
        fit: StackFit.passthrough,
        clipBehavior: Clip.hardEdge,
        children: [
          Positioned(
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
            child: Ct(
              cor: previa == null ? null : corHex(previa),
            ), // sem cor = a do tema
          ),
          Ct(
            padding: const EdgeInsets.all(20),
            child: col(
              [
                // Botões no TOPO (nos outros cartões ficam embaixo): este é comprido, e
                // Salvar tem de estar à vista enquanto se mexe nas cores.
                lin([
                  _tituloCartao('Personalização'),
                  const Expanded(child: SizedBox()),
                  if (!t)
                    Botao.texto(
                      'Cancelar',
                      aoClicar: _descartar,
                      largura: TamanhosConfiguracoes.botaoCancelar2.largura,
                      altura: TamanhosConfiguracoes.botaoCancelar2.altura,
                      idLayout: 'TamanhosConfiguracoes.botaoCancelar2',
                    ),
                  if (t)
                    Botao.contorno(
                      'Editar',
                      icone: Icones.editar,
                      aoClicar: () => app.exigirPermissao(
                        'config.personalizacao',
                        _destravar,
                      ),
                      largura: TamanhosConfiguracoes.botaoEditar3.largura,
                      altura: TamanhosConfiguracoes.botaoEditar3.altura,
                      idLayout: 'TamanhosConfiguracoes.botaoEditar3',
                    )
                  else
                    Botao(
                      'Salvar',
                      icone: Icons.save,
                      aoClicar: _salvar,
                      largura: TamanhosConfiguracoes.botaoSalvarCores.largura,
                      altura: TamanhosConfiguracoes.botaoSalvarCores.altura,
                      idLayout: 'TamanhosConfiguracoes.botaoSalvarCores',
                    ),
                ], idLayout: 'Grupo.config.lin.33'),
                _nota(
                  'A animação do baiacu ao entrar e o aviso do ambiente são escolha de cada '
                  'usuário. Cores do fundo e dos cartões, '
                  '${Nucleo.modoCliente ? 'só neste computador' : 'para o sistema inteiro'}. '
                  'Clique em Editar para mexer: a tela acompanha na hora, e as mudanças só '
                  'ficam valendo depois de Salvar.',
                ),
                corpo,
                if (erro.isNotEmpty)
                  Tx(
                    erro,
                    tam: Letra.apoio,
                    cor: Colors.red.shade700,
                    largura: TamanhosConfiguracoes.rotuloErro.largura,
                    altura: TamanhosConfiguracoes.rotuloErro.altura,
                    idLayout: 'TamanhosConfiguracoes.rotuloErro',
                  ),
              ],
              espaco: 12,
              idLayout: 'Grupo.config.col.11',
            ),
          ),
        ],
      ),
    );
  }
}

// ------------------------------------------------------------------------------------------- //
// Geral › Backup: backup e restauração em .zip e a troca da senha mestra
// ------------------------------------------------------------------------------------------- //
class _CartaoBanco extends _Cartao {
  _CartaoBanco(super.pai) {
    // No modo cliente (e no navegador), os bancos estão no servidor: a pasta deste computador
    // não diz nada, e nem é lida.
    if (Nucleo.modoCliente) {
      _pasta = 'Os bancos ficam no servidor.';
      return;
    }
    final raiz = ja<String>('nucleo.raiz').replaceAll('/', r'\');
    _pasta =
        '${raiz.endsWith(r'\') ? raiz.substring(0, raiz.length - 1) : raiz}\\database';
  }

  late final String _pasta;
  static const _rotulo = {'dados': 'dados', 'notas': 'notas'};

  // ---- fazer backup -------------------------------------------------------------------------- //
  Future<void> _abrirBackup() async {
    if (app.backupEmAndamento) return;
    final lido = await app.lerParaAbrir(
      'o backup',
      () => agoraMapa('backup.tamanhos'),
    );
    if (lido == null || !_vivo || app.backupEmAndamento) return;
    final tam = lido.$1;
    final dados = (tam['dados'] as num?) ?? 0;
    final notas = (tam['notas'] as num?) ?? 0;
    final soDados = Opcao('dados', 'Só os dados (${_mb(dados)})');
    // sem banco de notas ainda, só há os dados para guardar
    final opcoes = notas == 0
        ? [soDados]
        : [
            Opcao('tudo', 'Dados e notas (${_mb(dados + notas)})'),
            soDados,
            Opcao('notas', 'Só as notas (${_mb(notas)})'),
          ];
    late final Dialogo d;
    late final Suspensa dd;

    void continuar() {
      final partes = const {
        'tudo': ['dados', 'notas'],
        'dados': ['dados'],
        'notas': ['notas'],
      }[dd.valor ?? opcoes.first.chave]!;
      app.fecharDialogo();
      _salvarBackup(partes);
    }

    d = Dialogo(
      titulo: (_) => app.tituloComX('Fazer backup'),
      largura: 470,
      conteudo: (_) => col(
        [
          ListaSuspensa(
            estado: dd,
            rotulo: 'O que guardar',
            largura: TamanhosConfiguracoes.campoOQueGuardar.largura!,
            altura: TamanhosConfiguracoes.campoOQueGuardar.altura,
            idLayout: 'TamanhosConfiguracoes.campoOQueGuardar',
          ),
          _nota(
            'Dados: prestadores, clientes, serviços, certificados, usuários, '
            'séries e numerações (dados.db). Notas: todos os XMLs do Cofre, '
            'emitidos e recebidos (notas.db).',
          ),
          _nota(
            'O backup sai num arquivo .zip e só abre com a SENHA MESTRA. Não é '
            'comprimido — os bancos já são criptografados e não encolheriam —, '
            'então fica pronto no tempo de copiar os arquivos.',
          ),
        ],
        justa: true,
        espaco: 12,
        idLayout: 'Grupo.config.col.12',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosConfiguracoes.botaoCancelar3.largura,
          altura: TamanhosConfiguracoes.botaoCancelar3.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar3',
        ),
        Botao(
          'Continuar',
          icone: Icons.save_alt,
          aoClicar: continuar,
          largura: TamanhosConfiguracoes.botaoContinuar.largura,
          altura: TamanhosConfiguracoes.botaoContinuar.altura,
          idLayout: 'TamanhosConfiguracoes.botaoContinuar',
        ),
      ],
      idLayout: 'Janela.config.Dialogo.3',
    );
    dd = d.suspensa(valor: opcoes.first.chave, opcoes: opcoes)
      ..por(opcoes.first.chave);
    app.mostrarDialogo(d);
  }

  Future<void> _salvarBackup(List<String> partes) async {
    String? destino;
    try {
      final nome = await agora<String>('backup.nome_sugerido', {'partes': partes});
      destino = await salvarArquivo(
        titulo: 'Salvar backup (.zip)',
        nome: nome,
        extensoes: const ['zip'],
      );
    } catch (e) {
      app.toast('Não foi possível abrir o diálogo: $e', erro: true);
      return;
    }
    if (destino == null || destino.isEmpty) return;
    if (!destino.toLowerCase().endsWith('.zip')) destino += '.zip';
    final dest = destino;
    if (app.backupEmAndamento) return;
    app.backupEmAndamento = true;
    redesenhar();
    final h = app.toastProgresso('Gravando backup — 0%');
    app.emSegundoPlano(() async {
      Map r;
      try {
        r = await chamar<Map>(
          'backup.fazer',
          {'destino': dest, 'partes': partes},
          (aviso) {
            if (aviso is Map) {
              app.toastAndamento(
                h,
                '${aviso['etapa']} — ${aviso['percentual']}%',
              );
            }
          },
        );
      } catch (e) {
        registrar('Falha no backup: $e', nivel: 'error');
        app.toastFim(h, 'Falha no backup: $e', erro: true);
        return;
      } finally {
        app.backupEmAndamento = false;
        redesenhar();
      }
      final oQue = [
        for (final p in r['partes'] as List) _rotulo[p] ?? '$p',
      ].join(' e ');
      final extra = r['sem_notas'] == true
          ? ' O banco de notas ainda não existe: saíram só os dados.'
          : '';
      app.toastFim(
        h,
        'Backup ($oQue, ${_mb(r['bytes'] as num)}) salvo em: $dest.$extra',
      );
    });
  }

  // ---- restaurar backup ---------------------------------------------------------------------- //
  Future<void> _escolherRestauracao() async {
    String? arquivo;
    try {
      arquivo = await escolherArquivo(
        titulo: 'Escolher backup (.zip)',
        extensoes: const ['zip'],
      );
    } catch (e) {
      app.toast('Não foi possível abrir o diálogo: $e', erro: true);
      return;
    }
    if (arquivo != null && arquivo.isNotEmpty) _conferirBackup(arquivo, '');
  }

  Future<void> _conferirBackup(String origem, String senhaMestra) async {
    Map<String, dynamic> info;
    try {
      info = await chamar<Map<String, dynamic>>('backup.examinar', {
        'origem': origem,
        'senha_mestra': senhaMestra,
      });
    } on ErroNucleo catch (e) {
      if (!app.viva) return;
      if (e.tipo == 'SenhaMestraNecessaria') {
        _pedirSenhaDoBackup(origem, senhaMestra.isEmpty ? '' : '$e');
      } else {
        app.toast('$e', erro: true);
      }
      return;
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    if (app.viva) _confirmarRestauracao(origem, senhaMestra, info);
  }

  void _pedirSenhaDoBackup(String origem, String erro) {
    late final Dialogo d;
    late final TextEditingController senha;

    void continuar() {
      final digitada = senha.text;
      app.fecharDialogo();
      _conferirBackup(origem, digitada);
    }

    d = Dialogo(
      titulo: (_) => app.tituloComX('Backup de outro banco'),
      largura: 520,
      conteudo: (_) => col(
        [
          Tx(
            'Este backup foi cifrado com outra chave (outra instalação, ou '
            'anterior a uma troca de senha mestra). Digite a SENHA MESTRA '
            'dele, só para abri-lo — a desta instalação não muda:',
            tam: Letra.texto,
            largura: TamanhosConfiguracoes
                .rotuloEsteBackupFoiCifradoComOutraChaveOutra
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloEsteBackupFoiCifradoComOutraChaveOutra
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloEsteBackupFoiCifradoComOutraChaveOutra',
          ),
          CampoTexto(
            controle: senha,
            rotulo: 'Senha mestra do backup',
            largura: TamanhosConfiguracoes.campoSenhaMestraDoBackup.largura,
            focoInicial: true,
            senha: true,
            revelarSenha: true,
            aoEnviar: (_) => continuar(),
            altura: TamanhosConfiguracoes.campoSenhaMestraDoBackup.altura,
            idLayout: 'TamanhosConfiguracoes.campoSenhaMestraDoBackup',
          ),
          Tx(
            erro,
            cor: Colors.red.shade600,
            tam: Letra.apoio,
            largura: TamanhosConfiguracoes.rotuloErro2.largura,
            altura: TamanhosConfiguracoes.rotuloErro2.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloErro2',
          ),
        ],
        justa: true,
        espaco: 10,
        idLayout: 'Grupo.config.col.13',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosConfiguracoes.botaoCancelar4.largura,
          altura: TamanhosConfiguracoes.botaoCancelar4.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar4',
        ),
        Botao(
          'Continuar',
          aoClicar: continuar,
          largura: TamanhosConfiguracoes.botaoContinuar2.largura,
          altura: TamanhosConfiguracoes.botaoContinuar2.altura,
          idLayout: 'TamanhosConfiguracoes.botaoContinuar2',
        ),
      ],
      idLayout: 'Janela.config.Dialogo.4',
    );
    senha = d.texto();
    app.mostrarDialogo(d);
  }

  /// O que está em memória (usuário logado, prestador, telas) é dos bancos ANTIGOS: o
  /// programa fecha e reabre sozinho, já na tela de login.
  Future<void> _reiniciar() async {
    app.mostrarDialogo(
      Dialogo(
        titulo: (_) => textoTitulo('Backup restaurado'),
        conteudo: (_) => lin(
          [
            anel(tamanho: 20),
            Tx(
              'Reiniciando o aplicativo…',
              largura:
                  TamanhosConfiguracoes.rotuloReiniciandoOAplicativo.largura,
              altura: TamanhosConfiguracoes.rotuloReiniciandoOAplicativo.altura,
              idLayout: 'TamanhosConfiguracoes.rotuloReiniciandoOAplicativo',
            ),
          ],
          espaco: Medida.espacoEntreCampos,
          idLayout: 'Grupo.config.lin.34',
        ),
        idLayout: 'Janela.config.Dialogo.5',
      ),
    );
    await Future<void>.delayed(
      const Duration(milliseconds: 600),
    ); // deixa o aviso aparecer
    // até 10 s para um trabalho em segundo plano terminar
    for (var i = 0; i < 100 && app.trabalhos > 0; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 100));
    }
    if (await app.fechar(reabrir: true)) return;
    app.fecharDialogo();
    app.toast(
      'Backup restaurado. FECHE e reabra o aplicativo para recarregar tudo.',
    );
  }

  void _confirmarRestauracao(
    String origem,
    String senhaMestra,
    Map<String, dynamic> info,
  ) {
    final tem = (info['partes'] as List).cast<String>();
    const textos = {
      'dados': 'Dados — cadastros, certificados, usuários, séries e numerações',
      'notas': 'Notas — todos os XMLs do Cofre, de todos os prestadores',
    };
    // Backup com os dois bancos: dá para restaurar só um. Com um só, não há escolha.
    final marcado = {for (final p in tem) p: true};
    late final Dialogo d;

    void confirmar() {
      final partes = [
        for (final p in tem)
          if (marcado[p] == true) p,
      ];
      if (partes.isEmpty) {
        app.toast('Marque o que deve ser restaurado.', erro: true);
        return;
      }
      app.fecharDialogo();
      // Conferir, recifrar as notas e trocar os bancos leva alguns segundos num banco
      // grande: vai para segundo plano, com a tela travada por este aviso.
      final espera = Dialogo(
        titulo: (_) => textoTitulo('Restaurando o backup'),
        largura: 380,
        conteudo: (_) => lin(
          [
            anel(tamanho: 20),
            Flexible(
              child: Tx(
                'Conferindo e trocando os bancos…',
                largura: TamanhosConfiguracoes
                    .rotuloConferindoETrocandoOsBancos
                    .largura,
                altura: TamanhosConfiguracoes
                    .rotuloConferindoETrocandoOsBancos
                    .altura,
                idLayout:
                    'TamanhosConfiguracoes.rotuloConferindoETrocandoOsBancos',
              ),
            ),
          ],
          espaco: Medida.espacoEntreCampos,
          justa: true,
          idLayout: 'Grupo.config.lin.35',
        ),
        idLayout: 'Janela.config.Dialogo.6',
      );
      app.mostrarDialogo(espera);
      app.emSegundoPlano(() async {
        List feito;
        try {
          feito = await chamar<List>('backup.restaurar', {
            'origem': origem,
            'partes': partes,
            'senha_mestra': senhaMestra,
          });
        } catch (e) {
          registrar('Falha ao restaurar o backup: $e', nivel: 'error');
          app.fecharEsta(espera);
          app.toast('Falha na restauração: $e', erro: true);
          return;
        }
        registrar('Backup restaurado (${feito.join('+')}) a partir de $origem');
        app.fecharEsta(espera);
        pai.invalidar(); // invalida as telas guardadas
        unawaited(_reiniciar());
      });
    }

    final avisos = [
      if (tem.contains('dados'))
        'Dados: o usuário MASTER e a SENHA MESTRA continuam sendo os atuais; '
            'os demais usuários passam a ser os do backup, com as senhas deles.',
      if (tem.contains('notas'))
        'Notas: as do backup entram no lugar de TODAS as que estão no Cofre; '
            'o que tiver chegado depois dele volta ao sincronizar.',
    ];
    final feitoEm = (info['feito_em'] as String?) ?? '';
    final quando = feitoEm.isEmpty ? '' : dataHora(feitoEm);
    d = Dialogo(
      titulo: (_) => app.tituloComX('Restaurar backup'),
      largura: 540,
      conteudo: (_) => col(
        [
          Tx(
            'Isto SUBSTITUI o que está nesta instalação pelo conteúdo do backup'
            '${quando.isEmpty ? '' : ' (feito em $quando)'}:',
            tam: Letra.texto,
            largura: TamanhosConfiguracoes
                .rotuloIstoSUBSTITUIOQueEstaNestaInstalacaoPelo
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloIstoSUBSTITUIOQueEstaNestaInstalacaoPelo
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloIstoSUBSTITUIOQueEstaNestaInstalacaoPelo',
          ),
          Tx(
            origem,
            tam: Letra.codigo,
            fonte: 'Consolas',
            selecionavel: true,
            largura: TamanhosConfiguracoes.rotuloOrigem.largura,
            altura: TamanhosConfiguracoes.rotuloOrigem.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloOrigem',
          ),
          col(
            [
              for (final p in tem)
                Marcar(
                  idLayout: 'Checkbox.config.5',
                  valor: marcado[p],
                  rotulo: textos[p] ?? p,
                  desabilitado: tem.length == 1,
                  aoMudar: (v) {
                    marcado[p] = v ?? false;
                    d.atualizar();
                  },
                ),
            ],
            espaco: 0,
            justa: true,
            idLayout: 'Grupo.config.col.15',
          ),
          for (final t in avisos)
            Tx(
              t,
              tam: Letra.apoio,
              cor: Colors.orange.shade800,
              largura: TamanhosConfiguracoes.rotuloT3.largura,
              altura: TamanhosConfiguracoes.rotuloT3.altura,
              idLayout: 'TamanhosConfiguracoes.rotuloT3',
            ),
          Tx(
            'Em seguida o aplicativo reinicia sozinho.',
            tam: Letra.apoio,
            peso: FontWeight.bold,
            largura: TamanhosConfiguracoes
                .rotuloEmSeguidaOAplicativoReiniciaSozinho
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloEmSeguidaOAplicativoReiniciaSozinho
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloEmSeguidaOAplicativoReiniciaSozinho',
          ),
        ],
        justa: true,
        espaco: 10,
        idLayout: 'Grupo.config.col.14',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosConfiguracoes.botaoCancelar5.largura,
          altura: TamanhosConfiguracoes.botaoCancelar5.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar5',
        ),
        Botao(
          'Restaurar',
          icone: Icons.settings_backup_restore,
          fundo: Colors.red.shade700,
          cor: Colors.white,
          aoClicar: confirmar,
          largura: TamanhosConfiguracoes.botaoRestaurar.largura,
          altura: TamanhosConfiguracoes.botaoRestaurar.altura,
          idLayout: 'TamanhosConfiguracoes.botaoRestaurar',
        ),
      ],
      idLayout: 'Janela.config.Dialogo.7',
    );
    app.mostrarDialogo(d);
  }

  // ---- nova senha mestra ----------------------------------------------------------------------- //
  /// Gera uma senha mestra NOVA. Ela é mostrada ANTES de valer e só é aplicada no "Anotei":
  /// se o programa fechar antes, a antiga continua abrindo o banco.
  Future<void> _novaSenhaMestra() async {
    // A senha nova não vai para o log nem para o aviso de erro.
    final lida = await app.lerParaAbrir(
      'a troca da senha mestra',
      () => agora<String>('chaves.nova_senha_mestra'),
    );
    if (lida == null) return;
    final nova = lida.$1;
    late final Dialogo d;
    late final TextEditingController campo;

    void copiarSenha() {
      Clipboard.setData(ClipboardData(text: nova)).then(
        (_) =>
            app.toast('Senha copiada. Cole em local seguro e apague depois.'),
        onError: (Object e) {
          registrar(
            'Falha ao copiar para a área de transferência: $e',
            nivel: 'error',
          );
          app.toast(
            'Não consegui copiar — selecione o texto no campo e use Ctrl+C.',
            erro: true,
          );
        },
      );
    }

    Future<void> aplicar() async {
      app.fecharDialogo();
      try {
        await agora<Object?>('chaves.trocar_senha_mestra', {'nova': nova});
      } catch (e) {
        registrar('Erro ao trocar a senha mestra: $e', nivel: 'error');
        app.toast('A senha mestra NÃO foi trocada: $e', erro: true);
        return;
      }
      app.toast('Senha mestra trocada. A anterior não abre mais este banco.');
    }

    d = Dialogo(
      titulo: (_) => textoTitulo('Senha mestra de recuperação'),
      largura: 520,
      conteudo: (_) => col(
        [
          Tx(
            'Anote esta senha e guarde FORA do computador (papel). '
            'Ela NÃO será mostrada novamente:',
            largura: TamanhosConfiguracoes
                .rotuloAnoteEstaSenhaEGuardeFORADoComputador
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloAnoteEstaSenhaEGuardeFORADoComputador
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloAnoteEstaSenhaEGuardeFORADoComputador',
          ),
          lin(
            [
              Expanded(
                // A senha mestra nunca vai para o log (trilha da tela).
                child: ForaDaTrilha(
                  resumo: 'Senha mestra de recuperação: oculta',
                  child: CampoTexto(
                    controle: campo,
                    rotulo: 'Senha mestra de recuperação',
                    somenteLeitura: true,
                    expandir: true,
                    alinhamento: TextAlign.center,
                    estilo: const TextStyle(
                      fontSize: Letra.senhaMestra,
                      fontWeight: FontWeight.bold,
                      fontFamily: 'Consolas',
                    ),
                    largura: TamanhosConfiguracoes
                        .campoSenhaMestraDeRecuperacao
                        .largura,
                    altura: TamanhosConfiguracoes
                        .campoSenhaMestraDeRecuperacao
                        .altura,
                    idLayout:
                        'TamanhosConfiguracoes.campoSenhaMestraDeRecuperacao',
                  ),
                ),
              ),
              BotaoIcone(
                Icons.content_copy,
                dica: 'Copiar',
                aoClicar: copiarSenha,
                largura: TamanhosConfiguracoes.botaoCopiar.largura,
                altura: TamanhosConfiguracoes.botaoCopiar.altura,
                idLayout: 'TamanhosConfiguracoes.botaoCopiar',
              ),
            ],
            espaco: 4,
            idLayout: 'Grupo.config.lin.36',
          ),
          _nota(_textoSenhaMestra),
          Tx(
            'Ao confirmar, a senha mestra atual deixa de valer para este banco. '
            'Os backups feitos até agora continuam abrindo só com a antiga.',
            tam: Letra.apoio,
            cor: Colors.orange.shade800,
            largura: TamanhosConfiguracoes
                .rotuloAoConfirmarASenhaMestraAtualDeixaDe
                .largura,
            altura: TamanhosConfiguracoes
                .rotuloAoConfirmarASenhaMestraAtualDeixaDe
                .altura,
            idLayout:
                'TamanhosConfiguracoes.rotuloAoConfirmarASenhaMestraAtualDeixaDe',
          ),
        ],
        justa: true,
        espaco: 12,
        idLayout: 'Grupo.config.col.16',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosConfiguracoes.botaoCancelar6.largura,
          altura: TamanhosConfiguracoes.botaoCancelar6.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar6',
        ),
        Botao(
          'Anotei, trocar agora',
          icone: Icones.confirmar,
          aoClicar: aplicar,
          largura: TamanhosConfiguracoes.botaoAnoteiTrocarAgora.largura,
          altura: TamanhosConfiguracoes.botaoAnoteiTrocarAgora.altura,
          idLayout: 'TamanhosConfiguracoes.botaoAnoteiTrocarAgora',
        ),
      ],
      idLayout: 'Janela.config.Dialogo.8',
    );
    campo = d.texto(nova);
    app.mostrarDialogo(d);
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Backup'),
    _nota(
      'Tudo o que o programa guarda está em dois bancos, na pasta abaixo: dados.db '
      '(cadastros, certificados, usuários, séries e numerações) e notas.db (os '
      'XMLs do Cofre). Os dois são criptografados por inteiro e só abrem com a '
      'senha de um usuário ou com a SENHA MESTRA. O backup é um arquivo .zip com '
      'os dados, com as notas ou com os dois. O dados.key, ao lado deles, não '
      'precisa de backup: é refeito a partir do banco sempre que faltar.',
    ),
    Tx(
      _pasta,
      tam: Letra.codigo,
      fonte: 'Consolas',
      selecionavel: true,
      cor: Colors.grey.shade800,
      largura: TamanhosConfiguracoes.rotuloPasta.largura,
      altura: TamanhosConfiguracoes.rotuloPasta.altura,
      idLayout: 'TamanhosConfiguracoes.rotuloPasta',
    ),
    lin(
      [
        Botao(
          'Fazer backup…',
          icone: Icons.save_alt,
          desabilitado: app.backupEmAndamento,
          aoClicar: () =>
              app.exigirPermissao('config.backup.exportar', _abrirBackup),
          largura: TamanhosConfiguracoes.botaoFazerBackup.largura,
          altura: TamanhosConfiguracoes.botaoFazerBackup.altura,
          idLayout: 'TamanhosConfiguracoes.botaoFazerBackup',
        ),
        // Restauração é destrutiva: exige senha de nível 3 antes do seletor de arquivo.
        Botao.contorno(
          'Restaurar backup…',
          icone: Icons.settings_backup_restore,
          desabilitado: Nucleo.modoCliente,
          dica: Nucleo.modoCliente ? _soNoServidor : null,
          aoClicar: () => app.exigirPermissao(
            'config.backup.restaurar',
            () => unawaited(_escolherRestauracao()),
          ),
          largura: TamanhosConfiguracoes.botaoRestaurarBackup.largura,
          altura: TamanhosConfiguracoes.botaoRestaurarBackup.altura,
          idLayout: 'TamanhosConfiguracoes.botaoRestaurarBackup',
        ),
      ],
      quebra: true,
      idLayout: 'Grupo.config.lin.37',
    ),
  ]);
}

// ------------------------------------------------------------------------------------------- //
// Geral › Backup: backup automático agendado
// ------------------------------------------------------------------------------------------- //
class _CartaoBackupAutomatico extends _Cartao {
  _CartaoBackupAutomatico(super.pai, Map? situacao, String? falha) {
    _ddIntervalo = Suspensa(
      opcoes: const [
        Opcao('6', 'A cada 6 horas'),
        Opcao('12', 'A cada 12 horas'),
        Opcao('24', 'Uma vez por dia'),
        Opcao('168', 'Uma vez por semana'),
      ],
    );
    _ddPartes = Suspensa(
      opcoes: const [
        Opcao('tudo', 'Dados e notas'),
        Opcao('dados', 'Só os dados'),
        Opcao('notas', 'Só as notas'),
      ],
    );
    _ddManter = Suspensa(
      opcoes: [
        for (final n in const [3, 5, 7, 10, 15, 30, 60])
          Opcao('$n', 'Os $n mais recentes'),
      ],
    );
    _ddHorario = Suspensa(
      opcoes: const [
        Opcao('livre', 'Qualquer horário'),
        Opcao('fixo', 'Horário personalizado'),
      ],
    );
    _ddDia = Suspensa(
      opcoes: const [
        Opcao('1', 'Segunda-feira'),
        Opcao('2', 'Terça-feira'),
        Opcao('3', 'Quarta-feira'),
        Opcao('4', 'Quinta-feira'),
        Opcao('5', 'Sexta-feira'),
        Opcao('6', 'Sábado'),
        Opcao('7', 'Domingo'),
      ],
    );
    _edicao = _Edicao(
      this,
      permissao: 'config.backup.automatico',
      titulo: 'Backup automático',
      salvar: _salvar,
      valores: [
        _Valor(() => _ativo, (v) => _ativo = v as bool),
        _lista(_ddIntervalo),
        _lista(_ddPartes),
        _lista(_ddManter),
        _lista(_ddHorario),
        _texto(_hora),
        _lista(_ddDia),
        _Valor(() => _pasta, (v) => _pasta = v as String),
      ],
    );
    // No Modo Cliente os bancos são do servidor: nada a ler aqui (ver _Leitura.ler).
    if (!Nucleo.modoCliente) {
      if (situacao != null) _aplicar(situacao);
      _falhaLeitura = falha;
      app.tiqueBackupAutomatico.addListener(_backupMudou);
    }
  }

  late final Suspensa _ddIntervalo, _ddPartes, _ddManter, _ddHorario, _ddDia;
  final _hora = TextEditingController();
  late final _Edicao _edicao;
  bool _ativo = false;
  String _pasta = '';
  Map _ultimo = const {};
  bool _vencido = false;
  int _proximo = 0;
  String? _falhaLeitura;

  @override
  void descartar() {
    app.tiqueBackupAutomatico.removeListener(_backupMudou);
    _ddIntervalo.dispose();
    _ddPartes.dispose();
    _ddManter.dispose();
    _ddHorario.dispose();
    _ddDia.dispose();
    _hora.dispose();
    super.descartar();
  }

  /// Um backup automático começou ou terminou: relê a situação (sem mexer numa edição aberta).
  void _backupMudou() {
    pai._banco.redesenhar();
    redesenhar();
    unawaited(() async {
      try {
        final s = await chamar<Map>('backup.automatico_situacao');
        if (!_vivo) return;
        _aplicar(s, config: _edicao.travado);
        redesenhar();
      } catch (_) {
        // A situação volta na próxima leitura.
      }
    }());
  }

  void _aplicar(Map s, {bool config = true}) {
    _falhaLeitura = null;
    _ultimo = (s['ultimo'] as Map?) ?? const {};
    _vencido = s['vencido'] == true;
    _proximo = (s['proximo'] as num?)?.toInt() ?? 0;
    if (!config) return;
    final c = (s['config'] as Map?) ?? const {};
    _ativo = c['ativo'] == true;
    _pasta = '${c['pasta'] ?? ''}';
    _ddIntervalo
      ..por('${c['intervalo_horas'] ?? 24}')
      ..avisar();
    final partes = [for (final p in (c['partes'] as List? ?? const [])) '$p'];
    _ddPartes
      ..por(
        partes.contains('dados') && partes.contains('notas')
            ? 'tudo'
            : partes.contains('notas')
            ? 'notas'
            : 'dados',
      )
      ..avisar();
    final manter = '${c['manter'] ?? 10}';
    _ddManter
      ..por(_ddManter.opcoes.any((o) => o.chave == manter) ? manter : '10')
      ..avisar();
    final horario = '${c['horario'] ?? ''}';
    _ddHorario
      ..por(horario.isEmpty ? 'livre' : 'fixo')
      ..avisar();
    _hora.text = horario;
    final dia = '${c['dia_semana'] ?? 1}';
    _ddDia
      ..por(_ddDia.opcoes.any((o) => o.chave == dia) ? dia : '1')
      ..avisar();
  }

  bool get _horarioFixo => _ddHorario.valor == 'fixo';
  bool get _semanal => _ddIntervalo.valor == '168';

  /// Hora digitada: só dígitos, com os dois pontos depois da hora (1230 → 12:30).
  static String _mascaraHora(String texto) {
    var d = texto.replaceAll(RegExp(r'\D'), '');
    if (d.length > 4) d = d.substring(0, 4);
    return d.length <= 2 ? d : '${d.substring(0, 2)}:${d.substring(2)}';
  }

  Future<bool> _salvar() async {
    final partes = switch (_ddPartes.valor) {
      'dados' => ['dados'],
      'notas' => ['notas'],
      _ => ['dados', 'notas'],
    };
    if (_horarioFixo && _hora.text.trim().isEmpty) {
      app.toast('Digite o horário do backup (ex.: 12:30).', erro: true);
      return false;
    }
    Map<String, dynamic> salvo;
    try {
      salvo = await agoraMapa('backup.automatico_salvar', {
        'config': {
          'ativo': _ativo,
          'intervalo_horas': int.tryParse(_ddIntervalo.valor ?? '') ?? 24,
          'pasta': _pasta,
          'partes': partes,
          'manter': int.tryParse(_ddManter.valor ?? '') ?? 10,
          'horario': _horarioFixo ? _hora.text.trim() : '',
          'dia_semana': int.tryParse(_ddDia.valor ?? '') ?? 1,
        },
      });
    } catch (e) {
      app.toast('Não foi possível gravar o backup automático: $e', erro: true);
      return false;
    }
    if (!_vivo) {
      app.toast('Backup automático salvo.');
      return true;
    }
    _aplicar(salvo);
    app.toast(
      !_ativo
          ? 'Backup automático desligado.'
          : _horarioFixo && _proximo > 0
          ? 'Backup automático ligado. O próximo sai em ${_quando(_proximo)}, com o programa aberto.'
          : 'Backup automático ligado. O primeiro sai quando o programa ficar parado por 1 minuto.',
    );
    redesenhar();
    return true;
  }

  Future<void> _escolherPasta() async {
    String? escolhida;
    try {
      escolhida = await escolherPasta(
        pastaInicial: _pasta.isEmpty ? null : _pasta,
      );
    } catch (e) {
      app.toast('Não foi possível abrir o diálogo: $e', erro: true);
      return;
    }
    if (!_vivo || escolhida == null || escolhida.isEmpty) return;
    _pasta = escolhida;
    redesenhar();
  }

  static String _quando(int epoca) {
    final d = DateTime.fromMillisecondsSinceEpoch(epoca * 1000);
    String z(int x) => x.toString().padLeft(2, '0');
    return '${z(d.day)}/${z(d.month)}/${d.year} às ${z(d.hour)}:${z(d.minute)}';
  }

  /// (texto, é erro?) da última tentativa e do próximo backup.
  List<(String, bool)> _situacao() {
    if (_falhaLeitura case final falha?) {
      return [('Não foi possível ler o backup automático: $falha', true)];
    }
    if (app.backupEmAndamento) return [('Backup em andamento…', false)];
    final linhas = <(String, bool)>[];
    final quando = (_ultimo['quando'] as num?)?.toInt() ?? 0;
    final certoEm = (_ultimo['certo_em'] as num?)?.toInt() ?? 0;
    if (quando == 0) {
      linhas.add(('Nenhum backup automático feito ainda.', false));
    } else if (_ultimo['ok'] == true) {
      final bytes = (_ultimo['bytes'] as num?) ?? 0;
      linhas.add((
        'Último backup automático: ${_quando(quando)} (${_mb(bytes)}).',
        false,
      ));
    } else {
      linhas.add((
        'A tentativa de ${_quando(quando)} falhou: ${_ultimo['erro']}',
        true,
      ));
      if (certoEm > 0) {
        linhas.add(('Último que deu certo: ${_quando(certoEm)}.', false));
      }
    }
    if (_ativo && _pasta.isNotEmpty) {
      linhas.add((
        _vencido || _proximo <= 0
            ? 'Próximo: assim que o programa ficar parado por 1 minuto.'
            : _horarioFixo
            ? 'Próximo: ${_quando(_proximo)}, com o programa aberto.'
            : 'Próximo: a partir de ${_quando(_proximo)}, com o programa aberto.',
        false,
      ));
    }
    return linhas;
  }

  @override
  Widget construir(BuildContext context) {
    if (Nucleo.modoCliente) {
      return _moldura([
        _tituloCartao('Backup automático'),
        _nota(
          'No Modo Cliente, os bancos ficam no servidor: o backup automático não roda neste computador.',
        ),
      ]);
    }
    final t = _edicao.travado;
    final erro = Theme.of(context).colorScheme.error;
    final arquivo = '${_ultimo['arquivo'] ?? ''}';
    return _moldura([
      _tituloCartao('Backup automático'),
      _nota(
        'Grava um backup .zip na pasta escolhida, de tempos em tempos ou num horário escolhido, e apaga os automáticos mais antigos (os seus backups feitos à mão ficam). Roda com o programa aberto e um usuário logado, depois de 1 minuto sem uso; com o programa fechado, espera a próxima abertura.',
      ),
      Marcar(
        idLayout: 'Checkbox.config.backupAutomatico',
        valor: _ativo,
        rotulo: 'Fazer backup automático',
        desabilitado: t,
        aoMudar: (v) {
          _ativo = v ?? false;
          redesenhar();
        },
      ),
      lin(
        [
          ListaSuspensa(
            estado: _ddIntervalo,
            rotulo: 'Frequência',
            largura: TamanhosConfiguracoes.campoFrequenciaBackup.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoFrequenciaBackup.altura,
            aoSelecionar: (_) => redesenhar(),
            idLayout: 'TamanhosConfiguracoes.campoFrequenciaBackup',
          ),
          ListaSuspensa(
            estado: _ddPartes,
            rotulo: 'O que guardar',
            largura: TamanhosConfiguracoes.campoPartesBackupAuto.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoPartesBackupAuto.altura,
            idLayout: 'TamanhosConfiguracoes.campoPartesBackupAuto',
          ),
          ListaSuspensa(
            estado: _ddManter,
            rotulo: 'Manter',
            largura: TamanhosConfiguracoes.campoManterBackup.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoManterBackup.altura,
            idLayout: 'TamanhosConfiguracoes.campoManterBackup',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.backupAutoCampos',
      ),
      lin(
        [
          ListaSuspensa(
            estado: _ddHorario,
            rotulo: 'Horário',
            largura: TamanhosConfiguracoes.campoHorarioBackup.largura!,
            desabilitado: t,
            altura: TamanhosConfiguracoes.campoHorarioBackup.altura,
            aoSelecionar: (_) => redesenhar(),
            idLayout: 'TamanhosConfiguracoes.campoHorarioBackup',
          ),
          if (_horarioFixo)
            CampoTexto(
              controle: _hora,
              rotulo: 'Hora',
              dica: '12:30',
              mascara: _mascaraHora,
              maximo: 5,
              ocultarContador: true,
              desabilitado: t,
              largura: TamanhosConfiguracoes.campoHoraBackup.largura,
              altura: TamanhosConfiguracoes.campoHoraBackup.altura,
              idLayout: 'TamanhosConfiguracoes.campoHoraBackup',
            ),
          if (_horarioFixo && _semanal)
            ListaSuspensa(
              estado: _ddDia,
              rotulo: 'Dia',
              largura: TamanhosConfiguracoes.campoDiaBackup.largura!,
              desabilitado: t,
              altura: TamanhosConfiguracoes.campoDiaBackup.altura,
              idLayout: 'TamanhosConfiguracoes.campoDiaBackup',
            ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.backupAutoHorario',
      ),
      lin(
        [
          Botao.contorno(
            'Escolher pasta…',
            icone: Icons.folder_open,
            desabilitado: t,
            aoClicar: () => unawaited(_escolherPasta()),
            largura: TamanhosConfiguracoes.botaoPastaBackupAuto.largura,
            altura: TamanhosConfiguracoes.botaoPastaBackupAuto.altura,
            idLayout: 'TamanhosConfiguracoes.botaoPastaBackupAuto',
          ),
          Expanded(
            child: Tx(
              _pasta.isEmpty ? 'Nenhuma pasta escolhida.' : _pasta,
              tam: Letra.codigo,
              fonte: 'Consolas',
              selecionavel: _pasta.isNotEmpty,
              cor: Colors.grey.shade800,
              linhas: 2,
              corte: TextOverflow.ellipsis,
              dica: _pasta.isEmpty ? null : _pasta,
              largura: TamanhosConfiguracoes.rotuloPastaBackupAuto.largura,
              altura: TamanhosConfiguracoes.rotuloPastaBackupAuto.altura,
              idLayout: 'TamanhosConfiguracoes.rotuloPastaBackupAuto',
            ),
          ),
        ],
        idLayout: 'Grupo.config.lin.backupAutoPasta',
      ),
      for (final (texto, eErro) in _situacao())
        Tx(
          texto,
          tam: Letra.apoio,
          cor: eErro ? erro : Colors.grey.shade800,
          dica: arquivo.isEmpty ? null : arquivo,
          largura: TamanhosConfiguracoes.rotuloSituacaoBackupAuto.largura,
          altura: TamanhosConfiguracoes.rotuloSituacaoBackupAuto.altura,
          idLayout: 'TamanhosConfiguracoes.rotuloSituacaoBackupAuto',
        ),
      lin(
        [
          ..._edicao.botoes(),
          Botao.contorno(
            'Fazer agora',
            icone: Icons.backup_outlined,
            desabilitado: app.backupEmAndamento || _pasta.isEmpty || !t,
            dica: _pasta.isEmpty
                ? 'Escolha a pasta e salve antes'
                : !t
                ? 'Salve as mudanças antes'
                : 'Grava um backup automático agora, na pasta escolhida',
            aoClicar: () => app.exigirPermissao(
              'config.backup.exportar',
              () => unawaited(app.backupAutomatico(agoraMesmo: true)),
            ),
            largura: TamanhosConfiguracoes.botaoBackupAgora.largura,
            altura: TamanhosConfiguracoes.botaoBackupAgora.altura,
            idLayout: 'TamanhosConfiguracoes.botaoBackupAgora',
          ),
        ],
        quebra: true,
        idLayout: 'Grupo.config.lin.backupAutoBotoes',
      ),
    ]);
  }
}

class _CartaoSenhaMestra extends _Cartao {
  _CartaoSenhaMestra(super.pai);
  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Senha mestra'),
    _nota(
      'Troque a senha mestra de recuperação. É necessária a senha de um usuário de nível 4.',
    ),
    Botao.contorno(
      'Nova senha mestra…',
      icone: Icons.key,
      desabilitado: Nucleo.modoCliente,
      dica: Nucleo.modoCliente ? _soNoServidor : null,
      aoClicar: () => app.exigirPermissao(
        'config.senha_mestra',
        () => pai._banco._novaSenhaMestra(),
        titulo: 'Nova senha mestra',
        semprePedirSenha: true,
      ),
      largura: TamanhosConfiguracoes.botaoNovaSenhaMestra.largura,
      altura: TamanhosConfiguracoes.botaoNovaSenhaMestra.altura,
      idLayout: 'TamanhosConfiguracoes.botaoNovaSenhaMestra',
    ),
  ]);
}

// ------------------------------------------------------------------------------------------- //
// Atualizações
// ------------------------------------------------------------------------------------------- //
class _CartaoAtualizacao extends _Cartao {
  _CartaoAtualizacao(super.pai) {
    _ler();
  }

  Map<String, dynamic> _e = const {};
  final _intervalo = Suspensa();

  static String _rotuloIntervalo(int h) => switch (h) {
    0 => 'Ao abrir o programa',
    1 => 'A cada 1 hora',
    24 => 'Uma vez por dia',
    _ => 'A cada $h horas',
  };

  void _ler() {
    // No navegador não há programa instalado para atualizar (ver `construir`).
    if (kIsWeb) return;
    try {
      _e = jaMapa('atualizacao.estado');
    } catch (_) {
      _e = const {};
    }
    final opcoes = [
      for (final h in (_e['opcoes_intervalo'] as List? ?? const [0, 1, 6, 24]))
        (h as num).toInt(),
    ];
    _intervalo.opcoes = [for (final h in opcoes) Opcao('$h', _rotuloIntervalo(h))];
    _intervalo.por('${_e['intervalo_horas'] ?? 24}');
    _intervalo.avisar();
  }

  @override
  void descartar() {
    _intervalo.dispose();
    super.descartar();
  }

  void _mudarIntervalo(int horas) {
    if (!app.temPermissao('config.atualizacao')) {
      _intervalo.por('${_e['intervalo_horas'] ?? 24}');
      _intervalo.avisar();
      app.exigirPermissao('config.atualizacao', () => _mudarIntervalo(horas));
      return;
    }
    try {
      _e = jaMapa('atualizacao.configurar', {'intervalo_horas': horas});
      app.toast('Procura automática: ${_rotuloIntervalo(horas).toLowerCase()}.');
    } catch (e) {
      app.toast('$e', erro: true);
    }
    _ler();
    redesenhar();
  }

  void _automatica(bool v) {
    if (!app.temPermissao('config.atualizacao')) {
      app.exigirPermissao('config.atualizacao', () => _automatica(v));
      return;
    }
    try {
      _e = jaMapa('atualizacao.configurar', {'automatica': v});
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    redesenhar();
  }

  static String _quando(Object? iso) {
    final d = DateTime.tryParse('${iso ?? ''}')?.toLocal();
    if (d == null) return 'nunca';
    String dois(int n) => n.toString().padLeft(2, '0');
    return '${dois(d.day)}/${dois(d.month)}/${d.year} às ${dois(d.hour)}:${dois(d.minute)}';
  }

  @override
  Widget construir(BuildContext context) {
    if (kIsWeb) {
      return _moldura([
        _tituloCartao('Atualizações'),
        _nota(
          'No navegador, o Baiacu acompanha a versão do Baiacu NFS-e Server: quando o servidor é '
          'atualizado, a página passa a usar a versão nova na próxima vez que for aberta.',
        ),
      ]);
    }
    final pulada = '${_e['pular'] ?? ''}';
    return _moldura([
      _tituloCartao('Atualizações'),
      _nota(
        'Versão instalada: ${_e['versao'] ?? '—'}  ·  Última procura: ${_quando(_e['ultima'])}'
        '${pulada.isEmpty ? '' : '  ·  Versão pulada: $pulada'}',
      ),
      _nota(
        'As versões novas saem na página do projeto no GitHub. A atualização baixa a versão '
        'nova, confere se o arquivo chegou inteiro e reinicia o programa. Cadastros, notas, '
        'certificados e configurações continuam como estão.',
      ),
      Marcar(
        valor: _e['automatica'] != false,
        rotulo: 'Procurar versão nova sozinho',
        rente: true,
        aoMudar: (v) => _automatica(v == true),
        idLayout: 'TamanhosConfiguracoes.marcarAtualizacaoAutomatica',
      ),
      ListaSuspensa(
        estado: _intervalo,
        rotulo: 'Frequência da procura',
        idLayout: 'Config.atualizacao.frequencia',
        largura: 210,
        desabilitado: _e['automatica'] == false,
        buscar: false,
        aoSelecionar: (v) {
          if (v != null) _mudarIntervalo(int.parse(v));
        },
      ),
      _nota(
        'A procura acontece 5 segundos depois de entrar e, com o programa aberto, sempre que o '
        'intervalo passa. "Ao abrir o programa" procura a cada entrada, e não com o programa '
        'aberto. Uma consulta sem novidade não gasta o limite do GitHub (60 por hora por '
        'endereço de internet).',
      ),
      if (_e['instalacao_incompleta'] == true) ...[
        Tx(
          'Falta concluir a atualização: esta instalação foi atualizada pelo botão e ainda usa '
          'o atualizador, o serviço de dados e as permissões das pastas do instalador anterior. '
          'Rode o instalador desta versão uma vez (o Windows pede a permissão de um '
          'administrador).',
          cor: corAviso, idLayout: 'Texto.config.concluirAtualizacao',
        ),
        Botao.contorno(
          'Concluir a atualização',
          icone: Icons.admin_panel_settings,
          aoClicar: () => concluirAtualizacao(app),
          idLayout: 'Config.atualizacao.botaoConcluir',
        ),
      ],
      if (_e['instalavel'] == false)
        _nota(
          'Esta cópia está em modo de desenvolvimento: ela avisa da versão nova, mas não se '
          'instala sozinha.',
        ),
      divisor(),
      lin([
        Botao(
          'Procurar atualizações agora',
          icone: Icons.system_update_alt,
          aoClicar: () async {
            await procurarAtualizacao(app);
            _ler();
            redesenhar();
          },
          largura: TamanhosConfiguracoes.botaoProcurarAtualizacao.largura,
          altura: TamanhosConfiguracoes.botaoProcurarAtualizacao.altura,
          idLayout: 'TamanhosConfiguracoes.botaoProcurarAtualizacao',
        ),
        Botao.contorno(
          'Acessar página GitHub',
          icone: Icons.open_in_new,
          aoClicar: () => abrirEndereco(
            '${_e['pagina_projeto'] ?? 'https://github.com/williamlala/baiacu-nfse'}',
          ),
          largura: TamanhosConfiguracoes.botaoPaginaGithub.largura,
          altura: TamanhosConfiguracoes.botaoPaginaGithub.altura,
          idLayout: 'TamanhosConfiguracoes.botaoPaginaGithub',
        ),
      ], idLayout: 'Grupo.config.lin.atualizacao'),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Geral › Emissão: tabelas tributárias do IBS/CBS (cClassTrib e Anexo VIII)
// ------------------------------------------------------------------------------------------- //
class _CartaoTabelas extends _Cartao {
  _CartaoTabelas(super.pai) {
    for (final amb in _ambientes) {
      for (final t in _tabelas) {
        _listas['$amb|$t'] = Suspensa();
      }
    }
    app.aoMudarTabelas.add(_ler);
    _ler();
  }

  static const _ambientes = [ambProducao, ambHomologacao];
  static const _tabelas = ['indop', 'classtrib', 'anexo8'];
  static const _nomes = {
    'indop': 'Indicador da operação (cIndOp)',
    'classtrib': 'CST e classificação (cClassTrib)',
    'anexo8': 'Correlação NBS (Anexo VIII)',
  };

  final Map<String, Suspensa> _listas = {};
  Map<String, dynamic> _s = const {};
  bool _ocupado = false;

  @override
  void descartar() {
    app.aoMudarTabelas.remove(_ler);
    for (final l in _listas.values) {
      l.dispose();
    }
    super.descartar();
  }

  /// Em segundo plano: abrir Configurações não espera a leitura dos arquivos das tabelas.
  void _ler() {
    chamar<Map>('catalogo.situacao_tabelas').then((v) {
      if (!_vivo) return;
      _s = Map<String, dynamic>.from(v);
      _sincronizar();
      redesenhar();
    }, onError: (Object _) {});
  }

  List<Map<String, dynamic>> get _versoes => [
    for (final v in (_s['versoes'] as List?) ?? const []) Map<String, dynamic>.from(v as Map),
  ];

  String _escolha(String amb, String tabela) =>
      '${((_s['escolha'] as Map?)?[amb] as Map?)?[tabela] ?? ''}';

  String _maisRecente(String amb, String tabela) =>
      '${((_s['mais_recente'] as Map?)?[amb] as Map?)?[tabela] ?? ''}';

  /// Versões que servem à tabela no ambiente, da mais nova para a mais velha. Cada uma aparece
  /// só pela data ("26/11/26"); a mais recente leva "(última)". De onde veio cada tabela fica
  /// no log. Uma versão com divergência só é marcada na lista aberta.
  List<Opcao> _opcoes(String amb, String tabela) {
    final recente = _maisRecente(amb, tabela);
    final servem = [
      for (final v in _versoes)
        if (((v['tabelas'] as List?) ?? const []).contains(tabela) &&
            (v['ambiente'] == '' || v['ambiente'] == amb))
          v,
    ]..sort((a, b) => '${b['data']}'.compareTo('${a['data']}'));
    return [
      for (final v in servem)
        Opcao(
          '${v['id']}',
          v['id'] == recente ? '${v['rotulo']} (última)' : '${v['rotulo']}',
          naLista: v['conferida'] == true ? null : '${v['rotulo']} (com divergência)',
        ),
    ];
  }

  /// As listas mostram a escolha gravada (também depois de um conflito ou de uma recusa).
  void _sincronizar() {
    for (final amb in _ambientes) {
      for (final t in _tabelas) {
        final l = _listas['$amb|$t']!;
        l.opcoes = _opcoes(amb, t);
        l.por(_escolha(amb, t));
        l.avisar();
      }
    }
  }

  void _escolher(String amb, String tabela, String? id) {
    if (id == null || id.isEmpty || id == _escolha(amb, tabela)) return;
    if (!app.temPermissao('config.tabelas.escolher')) {
      _sincronizar();
      app.exigirPermissao('config.tabelas.escolher', () => _escolher(amb, tabela, id));
      return;
    }
    final rotulo = _listas['$amb|$tabela']!.textoDe(id);
    _ocupado = true;
    redesenhar();
    app.emSegundoPlano(() async {
      try {
        final v = await chamar<Map>('catalogo.escolher_versao', {
          'ambiente': amb,
          'tabela': tabela,
          'versao': id,
          'revisao': _s['revisao'],
        });
        if (_vivo) _s = Map<String, dynamic>.from(v);
        // Na instalação, quem gravou foi o serviço de dados: a tela relê no próprio processo.
        ja<Object?>('catalogo.recarregar');
        app.toast('${_nomes[tabela]} em ${ambRotulos[amb]}: passou a usar a tabela de $rotulo.');
        if (!Nucleo.modoCliente) app.tabelasMudaram();
      } on ErroNucleo catch (e) {
        if (e.tipo == 'RevisaoDesatualizada') {
          final s = (e.dados as Map?)?['situacao'];
          if (s is Map && _vivo) _s = Map<String, dynamic>.from(s);
        }
        app.toast('$e', erro: true);
      } catch (e) {
        app.toast('Não foi possível trocar a tabela: $e', erro: true);
      }
      _ocupado = false;
      if (_vivo) _sincronizar();
      redesenhar();
    });
  }

  void _atualizar() {
    if (!app.temPermissao('config.tabelas')) {
      app.exigirPermissao('config.tabelas', _atualizar);
      return;
    }
    _ocupado = true;
    redesenhar();
    final h = app.toastProgresso('Procurando tabelas novas…');
    app.emSegundoPlano(() async {
      try {
        final r = Map<String, dynamic>.from(
          await chamar<Map>('catalogo.atualizar_tabelas', const {}, (v) {
            final etapa = (v as Map?)?['etapa'];
            if (etapa != null) app.toastAndamento(h, '$etapa');
          }),
        );
        ja<Object?>('catalogo.recarregar');
        final ambientes = [
          for (final a in (r['ambientes'] as List?) ?? const []) Map<String, dynamic>.from(a as Map),
        ];
        final falhou = ambientes.any((a) => a['ok'] != true);
        final divergente = ambientes.any((a) => a['novidade'] == true && a['conferida'] != true);
        app.toastFim(
          h,
          ambientes.map((a) => '${a['texto']}').join(' '),
          erro: falhou,
          aviso: divergente,
        );
        if (r['situacao'] is Map && _vivo) _s = Map<String, dynamic>.from(r['situacao'] as Map);
        if (!Nucleo.modoCliente) app.tabelasMudaram();
      } catch (e) {
        registrar('Falha ao atualizar as tabelas tributárias: $e', nivel: 'error');
        app.toastFim(h, 'Não foi possível atualizar as tabelas: $e', erro: true);
      }
      _ocupado = false;
      if (_vivo) _sincronizar();
      redesenhar();
    });
  }

  /// "Última verificação em 07/12/2026 às 06:17: nenhuma tabela nova." ou o que mudou.
  String? _ultima() {
    final u = _s['ultima'];
    if (u is! Map || u['em'] == null) return null;
    final em = '${u['em']}';
    final quando = em.length >= 16
        ? '${em.substring(8, 10)}/${em.substring(5, 7)}/${em.substring(0, 4)} às ${em.substring(11, 16)}'
        : dataHora(em);
    final ambientes = [for (final a in (u['ambientes'] as List?) ?? const []) a as Map];
    if (ambientes.isNotEmpty && ambientes.every((a) => a['ok'] == true && a['novidade'] != true)) {
      return 'Última verificação em $quando: nenhuma tabela nova.';
    }
    return 'Última verificação em $quando. ${ambientes.map((a) => '${a['texto']}').join(' ')}';
  }

  Widget _cabecalho(String t, Tamanho tam) => Tx(
    t,
    peso: FontWeight.w600,
    largura: tam.largura,
    altura: tam.altura,
    idLayout: '${tam.id}:$t',
  );

  @override
  Widget construir(BuildContext context) {
    final cliente = Nucleo.modoCliente;
    final ultima = _ultima();
    return _moldura([
      _tituloCartao('Tabelas tributárias (IBS/CBS)'),
      _nota(
        'As listas do IBS/CBS no cadastro de serviços e na emissão usam a tabela escolhida '
        'para o ambiente, vigente na data de competência da nota. Um código fora da tabela '
        'gera aviso na prévia, sem bloquear. A mais recente de cada lista está marcada '
        'como "(última)".',
      ),
      if (cliente)
        _nota('As tabelas vêm do servidor e valem para todos os computadores conectados.'),
      lin([
        _cabecalho('Tabela', TamanhosConfiguracoes.rotuloTabelaTributaria),
        for (final amb in _ambientes)
          _cabecalho(ambRotulos[amb]!, TamanhosConfiguracoes.listaVersaoTabela),
      ], idLayout: 'Grupo.config.tabelas.cabecalho'),
      for (final t in _tabelas)
        lin([
          Tx(
            _nomes[t]!,
            largura: TamanhosConfiguracoes.rotuloTabelaTributaria.largura,
            altura: TamanhosConfiguracoes.rotuloTabelaTributaria.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloTabelaTributaria:$t',
          ),
          for (final amb in _ambientes)
            ListaSuspensa(
              estado: _listas['$amb|$t']!,
              largura: TamanhosConfiguracoes.listaVersaoTabela.largura!,
              altura: TamanhosConfiguracoes.listaVersaoTabela.altura,
              buscar: false,
              desabilitado: _ocupado || _s.isEmpty,
              aoSelecionar: (v) => _escolher(amb, t, v),
              idLayout: 'TamanhosConfiguracoes.listaVersaoTabela:$amb:$t',
            ),
        ], idLayout: 'Grupo.config.tabelas.linha:$t'),
      lin([
        Botao.contorno(
          'Atualizar tabelas tributárias',
          icone: Icons.sync,
          desabilitado: _ocupado,
          aoClicar: _atualizar,
          largura: TamanhosConfiguracoes.botaoAtualizarTabelas.largura,
          altura: TamanhosConfiguracoes.botaoAtualizarTabelas.altura,
          idLayout: 'TamanhosConfiguracoes.botaoAtualizarTabelas',
        ),
        if (ultima != null)
          Tx(
            ultima,
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            idLayout: 'Config.tabelas.ultimaVerificacao',
          ),
      ], quebra: true, idLayout: 'Grupo.config.lin.tabelas'),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Geral › Emissão: redutor social da locação residencial (valor do mês corrigido pelo IPCA)
// ------------------------------------------------------------------------------------------- //
class _CartaoRedutor extends _Cartao {
  _CartaoRedutor(super.pai) {
    _ler();
  }

  Map<String, dynamic> _s = const {};
  bool _ocupado = false;

  /// O mês (AAAA-MM) cujo valor oficial está sendo digitado na linha.
  String? _editando;
  final _oficial = TextEditingController();

  @override
  void descartar() {
    _oficial.dispose();
    super.descartar();
  }

  /// Em segundo plano. A consulta automática ao IBGE (no máximo a cada 12 h) sai daqui e da
  /// emissão; enquanto ela corre, o cartão relê de 5 em 5 segundos (até 6 vezes).
  void _ler([int vez = 0]) {
    chamar<Map>('redutor.situacao').then((v) {
      if (!_vivo) return;
      _s = Map<String, dynamic>.from(v);
      redesenhar();
      if (_s['em_andamento'] == true && vez < 6) {
        Timer(const Duration(seconds: 5), () {
          if (_vivo) _ler(vez + 1);
        });
      }
    }, onError: (Object e) {
      registrar('Redutor social: não foi possível ler a tabela: $e', nivel: 'warning');
    });
  }

  List<Map<String, dynamic>> get _meses => [
    for (final m in (_s['meses'] as List?) ?? const []) Map<String, dynamic>.from(m as Map),
  ];

  static String _mes(Object? m) {
    final t = '${m ?? ''}';
    return t.length >= 7 ? '${t.substring(5, 7)}/${t.substring(0, 4)}' : t;
  }

  /// "R\$ 650,74" (decimalBrl já põe o símbolo).
  static String _real(Object? v) => v == null ? '' : decimalBrl('$v');

  /// "0,70" (o número vem com ponto; sempre duas casas).
  static String _numero(Object? v) {
    final n = double.tryParse('${v ?? ''}');
    return n == null ? '${v ?? ''}' : n.toStringAsFixed(2).replaceAll('.', ',');
  }

  void _atualizar() {
    if (!app.temPermissao('config.tabelas')) {
      app.exigirPermissao('config.tabelas', _atualizar);
      return;
    }
    _ocupado = true;
    redesenhar();
    final h = app.toastProgresso('Consultando o IPCA no IBGE…');
    app.emSegundoPlano(() async {
      try {
        final v = await chamar<Map>('redutor.atualizar');
        if (_vivo) _s = Map<String, dynamic>.from(v);
        final atual = _s['atual'] as Map?;
        app.toastFim(
          h,
          'IPCA atualizado até ${_mes(_s['ultimo_ipca'])}. Redutor social de '
          '${_mes(atual?['mes'])}: ${_real(atual?['valor'])}.',
        );
      } catch (e) {
        app.toastFim(h, '$e', erro: true);
        _ler();
      }
      _ocupado = false;
      redesenhar();
    });
  }

  void _editar(Map<String, dynamic> m) {
    if (!app.temPermissao('config.tabelas')) {
      app.exigirPermissao('config.tabelas', () => _editar(m));
      return;
    }
    _editando = '${m['mes']}';
    _oficial.text = _real(m['oficial']);
    redesenhar();
  }

  void _gravarOficial() {
    final mes = _editando;
    if (mes == null) return;
    final valor = brlDecimal(_oficial.text);
    _ocupado = true;
    redesenhar();
    app.emSegundoPlano(() async {
      try {
        final v = await chamar<Map>('redutor.definir_oficial', {'mes': mes, 'valor': valor});
        if (_vivo) _s = Map<String, dynamic>.from(v);
        _editando = null;
        app.toast(
          valor.isEmpty
              ? 'Redutor social de ${_mes(mes)}: volta a valer o valor calculado.'
              : 'Redutor social de ${_mes(mes)}: vale o valor oficial informado.',
        );
      } catch (e) {
        app.toast('$e', erro: true);
      }
      _ocupado = false;
      redesenhar();
    });
  }

  Widget _celula(String t, Tamanho tam, {bool negrito = false, Color? cor, String? id}) => Tx(
    t,
    peso: negrito ? FontWeight.w600 : null,
    cor: cor,
    largura: tam.largura,
    altura: tam.altura,
    idLayout: id ?? '${tam.id}:$t',
  );

  Widget _linha(Map<String, dynamic> m) {
    final mes = '${m['mes']}';
    final ipca = m['ipca'] == null
        ? 'sem reajuste'
        : '${_mes(m['ipca_mes'])}: ${_numero(m['ipca'])}%'
              '${m['proporcional'] == true ? ' (16 dias)' : ''}'
              '${m['provisorio'] == true ? ' (média)' : ''}';
    final editando = _editando == mes;
    final cinza = Colors.grey.shade700;
    return lin([
      _celula(_mes(mes), TamanhosConfiguracoes.colunaRedutorMes, negrito: true, id: 'Config.redutor.mes:$mes'),
      _celula(ipca, TamanhosConfiguracoes.colunaRedutorIpca, cor: cinza, id: 'Config.redutor.ipca:$mes'),
      _celula(_real(m['calculado']), TamanhosConfiguracoes.colunaRedutorValor, id: 'Config.redutor.calculado:$mes'),
      if (editando) ...[
        // Enter grava; Esc desiste (como o X).
        CallbackShortcuts(
          bindings: {const SingleActivator(LogicalKeyboardKey.escape): _cancelarOficial},
          child: CampoTexto(
            controle: _oficial,
            rotulo: 'Valor oficial',
            largura: TamanhosConfiguracoes.campoRedutorOficial.largura!,
            altura: TamanhosConfiguracoes.campoRedutorOficial.altura,
            denso: true,
            dicaMouse: 'Em branco, vale o valor calculado.',
            focoInicial: true,
            mascara: brlOuVazio,
            aoEnviar: (_) => _gravarOficial(),
            idLayout: TamanhosConfiguracoes.campoRedutorOficial.id,
          ),
        ),
        BotaoIcone(
          Icons.check,
          dica: 'Gravar o valor oficial',
          desabilitado: _ocupado,
          estilo: estiloBotaoDaLinha,
          aoClicar: _gravarOficial,
          idLayout: 'Config.redutor.gravarOficial',
        ),
        BotaoIcone(
          Icons.close,
          dica: 'Cancelar',
          desabilitado: _ocupado,
          estilo: estiloBotaoDaLinha,
          aoClicar: _cancelarOficial,
          idLayout: 'Config.redutor.cancelarOficial',
        ),
      ] else ...[
        _celula(
          m['oficial'] == null ? (m['provisorio'] == true ? 'Provisório' : '—') : _real(m['oficial']),
          TamanhosConfiguracoes.colunaRedutorValor,
          negrito: m['oficial'] != null,
          cor: m['oficial'] == null ? cinza : null,
          id: 'Config.redutor.oficial:$mes',
        ),
        BotaoIcone(
          Icones.editar,
          dica: 'Informar o valor oficial de ${_mes(mes)}',
          desabilitado: _ocupado || _editando != null,
          estilo: estiloBotaoDaLinha,
          aoClicar: () => _editar(m),
          idLayout: 'Config.redutor.editarOficial',
        ),
      ],
    ], idLayout: 'Grupo.config.redutor.linha');
  }

  void _cancelarOficial() {
    if (_ocupado || _editando == null) return;
    _editando = null;
    redesenhar();
  }

  /// "Última consulta em 18/12/2026 às 10:02 (IBGE…)." ou o erro da última tentativa.
  String? _ultima() {
    final em = '${_s['consultado_em'] ?? ''}';
    final erro = '${_s['ultimo_erro'] ?? ''}';
    final fonte = '${_s['fonte'] ?? ''}';
    final quando = em.length >= 16
        ? '${em.substring(8, 10)}/${em.substring(5, 7)}/${em.substring(0, 4)} às ${em.substring(11, 16)}'
        : '';
    final base = quando.isEmpty
        ? 'IPCA embutido no programa, até ${_mes(_s['ultimo_ipca'])}.'
        : 'IPCA até ${_mes(_s['ultimo_ipca'])}, consultado em $quando. Fonte: $fonte.';
    return erro.isEmpty ? base : '$base A última consulta falhou: $erro';
  }

  @override
  Widget construir(BuildContext context) {
    final meses = _meses;
    return _moldura([
      _tituloCartao('Redutor social da locação residencial'),
      _nota(
        'R\$ 600,00 por imóvel e por mês (LC 214/2025, art. 260), corrigidos todo mês pelo IPCA '
        '(Ato Conjunto RFB/CGIBS nº 13/2026). Na nota de aluguel residencial, a parcela 04 com o '
        'valor em branco recebe o que ainda cabe no mês para o imóvel, descontado o que outras '
        'notas do mesmo aluguel já usaram. O valor publicado pela Receita prevalece sobre o '
        'calculado: informe-o pelo lápis.',
      ),
      if (Nucleo.modoCliente)
        _nota('A tabela fica no servidor e vale para todos os computadores conectados.'),
      lin([
        _celula('Mês', TamanhosConfiguracoes.colunaRedutorMes, negrito: true, id: 'Config.redutor.cabecalho.mes'),
        _celula('IPCA aplicado', TamanhosConfiguracoes.colunaRedutorIpca, negrito: true, id: 'Config.redutor.cabecalho.ipca'),
        _celula('Calculado', TamanhosConfiguracoes.colunaRedutorValor, negrito: true, id: 'Config.redutor.cabecalho.calculado'),
        _celula('Oficial', TamanhosConfiguracoes.colunaRedutorValor, negrito: true, id: 'Config.redutor.cabecalho.oficial'),
      ], idLayout: 'Grupo.config.redutor.cabecalho'),
      if (meses.isEmpty) _nota('Carregando…'),
      for (final m in meses) _linha(m),
      lin([
        Botao.contorno(
          'Atualizar IPCA',
          icone: Icons.sync,
          desabilitado: _ocupado,
          aoClicar: _atualizar,
          largura: TamanhosConfiguracoes.botaoAtualizarRedutor.largura,
          altura: TamanhosConfiguracoes.botaoAtualizarRedutor.altura,
          idLayout: TamanhosConfiguracoes.botaoAtualizarRedutor.id,
        ),
        if (_s.isNotEmpty)
          Tx(
            _ultima()!,
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            idLayout: 'Config.redutor.ultimaConsulta',
          ),
      ], quebra: true, idLayout: 'Grupo.config.lin.redutor'),
    ]);
  }
}

// ------------------------------------------------------------------------------------------- //
// Geral › Logs: espaço máximo, prazo e máscara; exportação para o suporte
// ------------------------------------------------------------------------------------------- //
class _CartaoLogs extends _Cartao {
  _CartaoLogs(super.pai) {
    _ler();
    _edicao = _Edicao(
      this,
      permissao: 'config.logs',
      titulo: 'Logs',
      // Descartar a edição (sair da aba sem salvar) volta também o que as listas mostram.
      valores: [
        _Valor(() => _maxMb, (v) {
          _maxMb = v as int;
          _opcoes();
        }),
        _Valor(() => _dias, (v) {
          _dias = v as int;
          _opcoes();
        }),
        _Valor(() => _mascarar, (v) => _mascarar = v as bool),
        _Valor(() => _nivel, (v) {
          _nivel = v as String;
          _opcoes();
        }),
      ],
      salvar: () async {
        try {
          _s = await agoraMapa('registro.configurar', {
            'max_mb': _maxMb,
            'dias': _dias,
            'mascarar': _mascarar,
            'nivel': _nivel,
          });
          if (_vivo) _opcoes();
          aplicarNivelDoLog('${_s['nivel'] ?? 'normal'}');
          app.toast('Configuração dos logs salva.');
          return true;
        } catch (e) {
          app.toast('$e', erro: true);
          return false;
        }
      },
    );
  }

  final _tamanho = Suspensa();
  final _prazo = Suspensa();
  final _niveis = Suspensa();
  Map<String, dynamic> _s = const {};
  int _maxMb = 100;
  int _dias = 90;
  bool _mascarar = true;
  String _nivel = 'normal';
  late final _Edicao _edicao;

  /// O que cada nível grava, dito para quem escolhe.
  static String _explicacaoNivel(String nivel) => switch (nivel) {
    'debug' =>
      'Debug: também o diagnóstico técnico, como o tempo de cada operação e de cada botão '
          'acionado, sem dados nem textos da tela. Use quando o suporte pedir.',
    'debug_trilha' =>
      'Debug + trilha da tela: também o diagnóstico, cada clique e tudo o que apareceu na '
          'tela. O log cresce bem mais rápido: use por um período e volte ao normal.',
    _ =>
      'Normal: erros, avisos e o que o programa fez (emissões, consultas, envios, acessos e '
          'mudanças de configuração). Recomendado no dia a dia.',
  };

  static String _rotuloMb(int mb) => mb >= 1000 ? '${mb ~/ 1000} GB' : '$mb MB';
  static String _rotuloDias(int d) => switch (d) {
    90 => '3 meses',
    180 => '6 meses',
    365 => '1 ano',
    730 => '2 anos',
    _ => '$d dias',
  };

  /// Em segundo plano: contar os arquivos de log não segura a abertura de Configurações.
  void _ler() {
    _opcoes();
    chamar<Map>('registro.situacao').then((v) {
      _s = Map<String, dynamic>.from(v);
      if (!_edicao.aberto) {
        _maxMb = (_s['max_mb'] as num?)?.toInt() ?? 100;
        _dias = (_s['dias'] as num?)?.toInt() ?? 90;
        _mascarar = _s['mascarar'] != false;
        _nivel = _s['nivel'] as String? ?? 'normal';
      }
      _opcoes();
      redesenhar();
    }, onError: (Object _) {});
  }

  void _opcoes() {
    final mbs = [for (final v in (_s['opcoes_mb'] as List? ?? const [100])) (v as num).toInt()];
    final dias = [for (final v in (_s['opcoes_dias'] as List? ?? const [90])) (v as num).toInt()];
    _tamanho.opcoes = [for (final m in mbs) Opcao('$m', _rotuloMb(m))];
    _tamanho.por('$_maxMb');
    _tamanho.avisar();
    _prazo.opcoes = [for (final d in dias) Opcao('$d', _rotuloDias(d))];
    _prazo.por('$_dias');
    _prazo.avisar();
    final niveis = _s['opcoes_nivel'] as List? ?? const [];
    _niveis.opcoes = niveis.isEmpty
        ? const [Opcao('normal', 'Normal')]
        : [for (final n in niveis) Opcao('${(n as List)[0]}', '${n[1]}')];
    _niveis.por(_nivel);
    _niveis.avisar();
  }

  @override
  void descartar() {
    _tamanho.dispose();
    _prazo.dispose();
    _niveis.dispose();
    super.descartar();
  }

  String _ocupacao() {
    if (_s.isEmpty) return 'Conferindo o espaço ocupado pelos logs…';
    final total = (_s['total_bytes'] as num?) ?? 0;
    final n = (_s['arquivos'] as num?)?.toInt() ?? 0;
    final antigo = '${_s['mais_antigo'] ?? ''}';
    if (n == 0) return 'Ainda não há logs gravados.';
    return 'Hoje os logs ocupam ${tamanhoArquivo(total)} em $n arquivo${n == 1 ? '' : 's'}'
        '${antigo.isEmpty ? '' : ', o mais antigo de ${dataHora(antigo)}'}.';
  }

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Logs'),
    _nota(
      'Os logs registram o que o programa fez (emissões, consultas, envios, erros) e são o '
      'que o suporte usa para descobrir a causa de um problema. Um arquivo por dia; quando o '
      'total passa do limite ou do prazo, os mais antigos são apagados sozinhos.',
    ),
    _nota(_ocupacao()),
    lin([
      ListaSuspensa(
        estado: _tamanho,
        rotulo: 'Espaço máximo',
        largura: 170,
        desabilitado: _edicao.travado,
        buscar: false,
        idLayout: 'Config.logs.espacoMaximo',
        aoSelecionar: (v) {
          if (v != null) _maxMb = int.parse(v);
          redesenhar();
        },
      ),
      ListaSuspensa(
        estado: _prazo,
        rotulo: 'Guardar por',
        largura: 170,
        desabilitado: _edicao.travado,
        buscar: false,
        idLayout: 'Config.logs.prazo',
        aoSelecionar: (v) {
          if (v != null) _dias = int.parse(v);
          redesenhar();
        },
      ),
      ListaSuspensa(
        estado: _niveis,
        rotulo: 'Nível do log',
        largura: 240,
        desabilitado: _edicao.travado,
        buscar: false,
        idLayout: 'Config.logs.nivel',
        aoSelecionar: (v) {
          if (v != null) _nivel = v;
          redesenhar();
        },
      ),
    ], quebra: true, idLayout: 'Grupo.config.lin.logs'),
    _nota(_explicacaoNivel(_nivel)),
    Marcar(
      rente: true,
      valor: _mascarar,
      rotulo: 'Mascarar CPF, CNPJ e e-mail nos logs (recomendado)',
      desabilitado: _edicao.travado,
      aoMudar: (v) {
        _mascarar = v == true;
        redesenhar();
      },
      idLayout: 'Config.logs.mascarar',
    ),
    _nota(
      'Senhas, certificados e XMLs completos nunca vão para os logs. Ao exportar para o '
      'suporte, CPF, CNPJ e e-mail saem sempre mascarados, mesmo com a opção acima desligada. '
      'O pacote leva os logs dos últimos $diasLogsSuporte dias e o registro do atualizador.',
    ),
    lin([
      ..._edicao.botoes(bloqueio: Nucleo.modoCliente ? _soNoServidor : null),
      Botao.contorno(
        'Exportar logs para o suporte',
        icone: Icons.folder_zip_outlined,
        aoClicar: () => exportarLogsSuporte(app),
        largura: TamanhosConfiguracoes.botaoExportarLogs.largura,
        altura: TamanhosConfiguracoes.botaoExportarLogs.altura,
        idLayout: 'TamanhosConfiguracoes.botaoExportarLogs',
      ),
      Botao.contorno(
        'Abrir a pasta',
        icone: Icons.folder_open_outlined,
        // No modo cliente, a pasta é a do servidor, em outro computador.
        desabilitado: Nucleo.modoCliente || '${_s['pasta'] ?? ''}'.isEmpty,
        dica: Nucleo.modoCliente ? 'Os logs ficam no servidor.' : null,
        aoClicar: () => abrirCaminho(app, '${_s['pasta']}'),
        largura: TamanhosConfiguracoes.botaoAbrirPastaLogs.largura,
        altura: TamanhosConfiguracoes.botaoAbrirPastaLogs.altura,
        idLayout: 'TamanhosConfiguracoes.botaoAbrirPastaLogs',
      ),
    ], quebra: true, idLayout: 'Grupo.config.lin.logsBotoes'),
  ]);
}

/// Configurações › Apoie este projeto: o convite e o botão que abre a janela de doação.
class _CartaoApoio extends _Cartao {
  _CartaoApoio(super.pai);

  @override
  Widget construir(BuildContext context) => _moldura([
    _tituloCartao('Apoie este projeto'),
    Tx(
      'O Baiacu NFS-e é feito com carinho e distribuído de graça, sem anúncios e sem '
      'mensalidade. Se ele economiza o seu tempo, considere uma doação em criptomoeda.',
      largura: TamanhosConfiguracoes.rotuloApoio.largura,
      altura: TamanhosConfiguracoes.rotuloApoio.altura,
      idLayout: 'TamanhosConfiguracoes.rotuloApoio',
    ),
    lin([BotaoContribuir(app: app)], idLayout: 'Grupo.config.lin.apoio'),
  ]);
}
