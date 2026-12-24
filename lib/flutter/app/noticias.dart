/// "Notícias": o botão do topo ao lado de Registros, com as publicações oficiais do portal
/// gov.br/nfse (notícias do Comitê Gestor e documentos técnicos novos, como Notas Técnicas e
/// pacotes XSD). Ao clicar, abre um painel pequeno preso ao botão. Com o mouse parado sobre uma
/// publicação, aparece a prévia ao lado; clicar abre a notícia inteira numa janela do Baiacu
/// (o texto vem do portal, em blocos simples: nada do HTML é exibido como HTML). O número entre
/// parênteses conta o que o usuário ainda não viu.
///
/// O núcleo consulta o portal (`noticias.buscar`, no processo da tela, também no modo cliente)
/// pouco depois da entrada e de 6 em 6 horas. Desligado em Configurações › Geral, o botão some
/// e o portal não é consultado.
library;

import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../acesso/acesso.dart' show chaveDoUsuario;
import '../kit/flet.dart';
import '../kit/tabela.dart' show estiloBotaoDaLinha;
import '../nucleo.dart' show Preferencias;
import 'app.dart';
import 'sistema.dart' show abrirUrl;

/// Liga ou desliga as Notícias neste computador ("0" = desligadas; padrão: ligadas).
const metaNoticias = 'ui.noticias';

/// Até onde cada usuário já viu (data da publicação mais nova que ele viu).
const _prefixoVistas = 'ui.noticias_vistas';

const _paginaNoticias = 'https://www.gov.br/nfse/pt-br/noticias';

/// Sem nada visto ainda (primeira vez), contam como novas as publicações destes últimos dias.
const _diasNovasNaPrimeiraVez = 14;
const _intervalo = Duration(hours: 6);
const _primeiraConsulta = Duration(seconds: 8);

class Noticia {
  const Noticia(this.titulo, this.link, this.data, this.documento);
  final String titulo;
  final String link;

  /// `AAAA-MM-DDTHH:MM`.
  final String data;
  final bool documento;

  static Noticia? de(Object? v) {
    if (v is! Map) return null;
    final titulo = '${v['titulo'] ?? ''}';
    final link = '${v['link'] ?? ''}';
    final data = '${v['data'] ?? ''}';
    if (titulo.isEmpty ||
        !link.startsWith('https://www.gov.br/nfse/') ||
        data.length != 16) {
      return null;
    }
    return Noticia(titulo, link, data, v['tipo'] == 'documento');
  }
}

/// O estado das Notícias de uma sessão.
class Noticias {
  Noticias._(this.app);
  final App app;

  static final _porApp = Expando<Noticias>();
  static Noticias de(App app) => _porApp[app] ??= Noticias._(app);

  /// Redesenha o botão e o painel.
  final tique = ValueNotifier<int>(0);

  bool ativas = true;
  bool carregando = false;
  String? erro;
  String? aviso;
  List<Noticia> itens = const [];
  DateTime? atualizadoEm;
  String _vistasAte = '';
  bool _vistasLidas = false;
  Timer? _proxima;

  String get _chaveVistas => chaveDoUsuario(_prefixoVistas, app.usuario.id);

  /// Data a partir da qual uma publicação é nova para este usuário.
  String get _corte {
    if (_vistasAte.isNotEmpty) return _vistasAte;
    final d = DateTime.now().subtract(
      const Duration(days: _diasNovasNaPrimeiraVez),
    );
    return _iso(d);
  }

  bool nova(Noticia n) => n.data.compareTo(_corte) > 0;
  int get naoVistas => itens.where(nova).length;

  void _avisar() => tique.value++;

  /// Lê as preferências e agenda a primeira consulta. Chamado uma vez, ao entrar.
  Future<void> iniciar() async {
    try {
      ativas = await Preferencias.ler(metaNoticias) != '0';
    } catch (_) {
      ativas = true;
    }
    _avisar();
    if (ativas) _agendar(_primeiraConsulta);
  }

  void _agendar(Duration espera) {
    _proxima?.cancel();
    _proxima = null;
    if (!app.viva || !ativas) return;
    _proxima = app.agendar(espera, () => unawaited(atualizar()));
  }

  Future<void> _lerVistas() async {
    if (_vistasLidas) return;
    try {
      _vistasAte = await Preferencias.ler(_chaveVistas);
    } catch (_) {
      _vistasAte = '';
    }
    _vistasLidas = true;
  }

  /// Consulta o portal. Uma falha mantém a lista anterior e tenta de novo na próxima vez.
  Future<void> atualizar() async {
    if (!app.viva || !ativas || carregando) return;
    carregando = true;
    _avisar();
    try {
      await _lerVistas();
      final r = Map<String, dynamic>.from(await chamar<Map>('noticias.buscar'));
      final lidas = (r['itens'] as List? ?? const [])
          .map(Noticia.de)
          .whereType<Noticia>()
          .toList();
      itens = lidas;
      erro = null;
      aviso = r['aviso'] as String?;
      atualizadoEm = DateTime.now();
    } catch (e) {
      erro = '$e';
    } finally {
      carregando = false;
      if (app.viva) {
        _avisar();
        _agendar(_intervalo);
      }
    }
  }

  /// O usuário abriu o painel: tudo o que está na lista passa a ser visto.
  void marcarVistas() {
    if (itens.isEmpty) return;
    final mais = itens
        .map((n) => n.data)
        .reduce((a, b) => a.compareTo(b) >= 0 ? a : b);
    if (mais.compareTo(_vistasAte) <= 0) return;
    _vistasAte = mais;
    _vistasLidas = true;
    try {
      Preferencias.gravarJa(_chaveVistas, mais);
    } catch (e) {
      registrar(
        'Notícias: não foi possível guardar o que já foi visto: $e',
        nivel: 'warning',
      );
    }
    _avisar();
  }

  final _leituras = <String, Future<Map<String, dynamic>>>{};

  /// O texto de uma notícia (guardado na sessão; uma falha não fica guardada).
  Future<Map<String, dynamic>> ler(String link) =>
      _leituras.putIfAbsent(link, () {
        final f = chamar<Map>('noticias.ler', {
          'link': link,
        }).then((m) => Map<String, dynamic>.from(m));
        f.catchError((Object _) {
          _leituras.remove(link);
          return const <String, dynamic>{};
        });
        return f;
      });

  /// Configurações › Geral.
  void definirAtivas(bool valor) {
    ativas = valor;
    if (!valor) {
      _proxima?.cancel();
      _proxima = null;
    } else if (atualizadoEm == null) {
      _agendar(const Duration(milliseconds: 300));
    }
    _avisar();
  }
}

String _dois(int n) => n.toString().padLeft(2, '0');
String _iso(DateTime d) =>
    '${d.year}-${_dois(d.month)}-${_dois(d.day)}T${_dois(d.hour)}:${_dois(d.minute)}';

/// "hoje, 15:42", "ontem, 09:10" ou "04/12/2026".
String quandoNoticia(String data, {DateTime? agora}) {
  final d = DateTime.tryParse(data);
  if (d == null) return '';
  final hoje = agora ?? DateTime.now();
  final dia = DateTime(d.year, d.month, d.day);
  final diferenca = DateTime(
    hoje.year,
    hoje.month,
    hoje.day,
  ).difference(dia).inDays;
  final hora = '${_dois(d.hour)}:${_dois(d.minute)}';
  if (diferenca == 0) return 'hoje, $hora';
  if (diferenca == 1) return 'ontem, $hora';
  return '${_dois(d.day)}/${_dois(d.month)}/${d.year}';
}

// ------------------------------------------------------------------------------------------- //
// Botão do topo e painel
// ------------------------------------------------------------------------------------------- //

const _larguraPainel = 420.0;
const _alturaMaxLista = 380.0;

class BotaoNoticias extends StatefulWidget {
  const BotaoNoticias({super.key, required this.app});
  final App app;

  @override
  State<BotaoNoticias> createState() => _BotaoNoticiasState();
}

class _BotaoNoticiasState extends State<BotaoNoticias> {
  /// O painel fica numa camada própria (OverlayEntry) com posição fixa, e não num
  /// OverlayPortal + CompositedTransformFollower: com o seguidor, as camadas de dentro do
  /// painel (halo dos botões, dicas, prévia) não conseguiam calcular a posição e a casca,
  /// ao se redesenhar durante o layout, reconstruía o portal ("debugNeedsLayout" e "paint
  /// transform" no modo de desenvolvimento: a tela vermelha ao passar o mouse).
  OverlayEntry? _painel;

  /// O que era novo quando o painel abriu: continua destacado enquanto ele estiver aberto.
  Set<String> _novasAoAbrir = const {};

  Noticias get _n => Noticias.de(widget.app);

  void _abrir() {
    final n = _n;
    final botao = context.findRenderObject() as RenderBox?;
    final overlay = Overlay.of(context);
    final camada = overlay.context.findRenderObject() as RenderBox?;
    if (botao == null || camada == null || !botao.hasSize) return;
    // Canto inferior direito do botão; a distância até a borda direita da janela se mantém
    // quando a janela muda de largura (o botão fica preso à direita da barra).
    final canto = botao.localToGlobal(
      botao.size.bottomRight(Offset.zero),
      ancestor: camada,
    );
    final direita = (camada.size.width - canto.dx).clamp(0.0, double.infinity);
    final topo = canto.dy + 6;
    _novasAoAbrir = {
      for (final i in n.itens)
        if (n.nova(i)) i.link,
    };
    final entrada = OverlayEntry(
      builder: (_) => _PainelNoticias(
        app: widget.app,
        noticias: n,
        topo: topo,
        direita: direita,
        novasAoAbrir: _novasAoAbrir,
        aoFechar: _fechar,
      ),
    );
    _painel = entrada;
    overlay.insert(entrada);
    n.marcarVistas();
    // Sem lista ainda (primeira consulta não terminou ou falhou): consulta agora.
    if (n.itens.isEmpty && !n.carregando) unawaited(n.atualizar());
    setState(() {});
  }

  void _tirarPainel() {
    final entrada = _painel;
    _painel = null;
    if (entrada == null) return;
    entrada.remove();
    entrada.dispose();
  }

  void _fechar() {
    _tirarPainel();
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    _tirarPainel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int>(
    valueListenable: _n.tique,
    builder: (context, _, _) {
      final n = _n;
      if (!n.ativas) return const SizedBox.shrink();
      final novas = n.naoVistas;
      return Botao.texto(
            null,
            filho: lin(
              [
                Ico(
                  novas > 0 ? Icons.campaign : Icons.campaign_outlined,
                  tamanho: 18,
                  idLayout: 'TamanhosNoticias.icone',
                ),
                // O número muda sozinho quando o portal publica: na trilha, só o nome.
                ForaDaTrilha(
                  resumo: 'Notícias',
                  child: Tx(
                    novas > 0 ? 'Notícias ($novas)' : 'Notícias',
                    tam: Letra.texto,
                    peso: novas > 0 ? FontWeight.bold : null,
                    largura: TamanhosNoticias.rotulo.largura,
                    altura: TamanhosNoticias.rotulo.altura,
                    idLayout: TamanhosNoticias.rotulo.id,
                  ),
                ),
              ],
              espaco: 6,
              justa: true,
              idLayout: 'Grupo.noticias.lin.botao',
            ),
            dica: 'Publicações oficiais do portal da NFS-e',
            aoClicar: () => _painel != null ? _fechar() : _abrir(),
            largura: TamanhosNoticias.botao.largura,
            altura: TamanhosNoticias.botao.altura,
            idLayout: TamanhosNoticias.botao.id,
          );
    },
  );
}

class _PainelNoticias extends StatelessWidget {
  const _PainelNoticias({
    required this.app,
    required this.noticias,
    required this.topo,
    required this.direita,
    required this.novasAoAbrir,
    required this.aoFechar,
  });
  final App app;
  final Noticias noticias;
  final double topo;
  final double direita;
  final Set<String> novasAoAbrir;
  final VoidCallback aoFechar;

  @override
  Widget build(BuildContext context) {
    final esquema = Theme.of(context).colorScheme;
    return Stack(
      children: [
        // Clique fora fecha (o clique solto já vai para a trilha).
        Positioned.fill(
          child: Gesto(
            trilha: '',
            cursor: SystemMouseCursors.basic,
            aoTocar: aoFechar,
            child: const ColoredBox(color: Colors.transparent),
          ),
        ),
        Positioned(
          top: topo,
          right: direita,
          child: Align(
            alignment: Alignment.topRight,
            widthFactor: 1,
            heightFactor: 1,
            child: CallbackShortcuts(
              bindings: {
                const SingleActivator(LogicalKeyboardKey.escape): aoFechar,
              },
              child: Focus(
                autofocus: true,
                child: SecaoNaTrilha(
                  chave: 'noticias',
                  nome: 'Notícias',
                  // Sem animação de entrada: o painel aparece já no primeiro quadro.
                  child: Material(
                    type: MaterialType.transparency,
                    child: Ct(
                      largura: _larguraPainel,
                      cor: esquema.surface,
                      raio: BorderRadius.circular(12),
                      borda: Border.all(
                        color: esquema.outlineVariant.withValues(alpha: 0.6),
                      ),
                      sombra: const [
                        BoxShadow(
                          color: Color(0x26000000),
                          blurRadius: 24,
                          offset: Offset(0, 8),
                        ),
                      ],
                      recorte: Clip.antiAlias,
                      idLayout: 'Noticias.painel',
                      child: ValueListenableBuilder<int>(
                        valueListenable: noticias.tique,
                        builder: (context, _, _) => col(
                          [
                            _cabecalho(context),
                            divisor(altura: 1),
                            _corpo(context),
                            divisor(altura: 1),
                            _rodape(context),
                          ],
                          espaco: 0,
                          justa: true,
                          idLayout: 'Grupo.noticias.col.painel',
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }

  Widget _cabecalho(BuildContext context) => Ct(
    padding: const EdgeInsets.fromLTRB(16, 12, 8, 10),
    child: lin(
      [
        Expanded(
          child: col(
            [
              Tx(
                'Notícias da NFS-e',
                tam: Letra.subtitulo,
                peso: FontWeight.w600,
                idLayout: 'Noticias.titulo',
              ),
              Tx(
                'Publicações oficiais do portal gov.br/nfse',
                tam: Letra.apoio,
                cor: Theme.of(context).colorScheme.onSurfaceVariant,
                idLayout: 'Noticias.subtitulo',
              ),
            ],
            espaco: 2,
            justa: true,
            idLayout: 'Grupo.noticias.col.titulo',
          ),
        ),
        noticias.carregando
            ? Ct(
                largura: 32,
                altura: 32,
                alinhar: Alignment.center,
                child: anel(tamanho: 16, traco: 2),
              )
            : BotaoIcone(
                Icons.refresh,
                dica: 'Atualizar',
                tamanho: 18,
                largura: 32,
                altura: 32,
                estilo: estiloBotaoDaLinha,
                aoClicar: () => unawaited(noticias.atualizar()),
                idLayout: 'Noticias.botaoAtualizar',
              ),
        BotaoIcone(
          Icons.close,
          dica: 'Fechar (Esc)',
          tamanho: 18,
          largura: 32,
          altura: 32,
          estilo: estiloBotaoDaLinha,
          aoClicar: aoFechar,
          idLayout: 'Noticias.botaoFechar',
        ),
      ],
      espaco: 2,
      idLayout: 'Grupo.noticias.lin.cabecalho',
    ),
  );

  Widget _estado(
    BuildContext context,
    IconData icone,
    String texto, {
    Widget? acao,
  }) => Ct(
    padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 28),
    alinhar: Alignment.center,
    child: col(
      [
        Ico(
          icone,
          tamanho: 28,
          cor: Theme.of(context).colorScheme.onSurfaceVariant,
          idLayout: 'Noticias.estado.icone',
        ),
        Tx(
          texto,
          tam: Letra.texto,
          alinhar: TextAlign.center,
          cor: Theme.of(context).colorScheme.onSurfaceVariant,
          idLayout: 'Noticias.estado.texto',
        ),
        if (acao != null) acao,
      ],
      espaco: 10,
      cruzado: CrossAxisAlignment.center,
      justa: true,
      idLayout: 'Grupo.noticias.col.estado',
    ),
  );

  Widget _corpo(BuildContext context) {
    final n = noticias;
    if (n.itens.isEmpty) {
      if (n.carregando || (n.atualizadoEm == null && n.erro == null)) {
        return _estado(
          context,
          Icons.cloud_download_outlined,
          'Buscando as últimas publicações…',
        );
      }
      if (n.erro != null) {
        return _estado(
          context,
          Icons.cloud_off_outlined,
          'Não foi possível consultar o portal da NFS-e agora.\n${n.erro}',
          acao: Botao.contorno(
            'Tentar de novo',
            aoClicar: () => unawaited(n.atualizar()),
            idLayout: 'Noticias.botaoTentar',
          ),
        );
      }
      return _estado(
        context,
        Icons.inbox_outlined,
        'Nenhuma publicação encontrada.',
      );
    }
    // No máximo 20 publicações (o núcleo corta): uma coluna rolável basta, e o painel encolhe
    // quando há poucas.
    return ConstrainedBox(
      constraints: const BoxConstraints(maxHeight: _alturaMaxLista),
      child: SingleChildScrollView(
        primary: false,
        padding: const EdgeInsets.symmetric(vertical: 6),
        child: col(
          [
            for (final item in n.itens)
              _LinhaNoticia(
                noticia: item,
                nova: novasAoAbrir.contains(item.link),
                noticias: n,
                aoAbrir: () {
                  aoFechar();
                  abrirNoticia(app, n, item);
                },
              ),
          ],
          espaco: 0,
          justa: true,
          idLayout: 'Grupo.noticias.col.lista',
        ),
      ),
    );
  }

  Widget _rodape(BuildContext context) {
    final n = noticias;
    final esquema = Theme.of(context).colorScheme;
    final quando = n.atualizadoEm;
    final String situacao;
    if (n.erro != null && n.itens.isNotEmpty) {
      situacao = 'Sem conexão com o portal: mostrando a última consulta.';
    } else if (n.aviso != null) {
      situacao = 'Parte das publicações não carregou.';
    } else if (quando != null) {
      situacao = 'Atualizado às ${_dois(quando.hour)}:${_dois(quando.minute)}';
    } else {
      situacao = '';
    }
    return Ct(
      padding: const EdgeInsets.fromLTRB(16, 6, 8, 6),
      child: lin(
        [
          Expanded(
            child: Tx(
              situacao,
              tam: Letra.apoio,
              cor: esquema.onSurfaceVariant,
              linhas: 1,
              corte: TextOverflow.ellipsis,
              dica: n.erro ?? n.aviso,
              idLayout: 'Noticias.situacao',
            ),
          ),
          Botao.texto(
            null,
            filho: lin(
              [
                Tx(
                  'Ver todas no gov.br',
                  tam: Letra.texto,
                  idLayout: 'Noticias.verTodas',
                ),
                const Icon(Icons.open_in_new, size: 14),
              ],
              espaco: 6,
              justa: true,
              idLayout: 'Grupo.noticias.lin.verTodas',
            ),
            dica: _paginaNoticias,
            aoClicar: () => abrirUrl(app, _paginaNoticias),
            idLayout: 'Noticias.botaoVerTodas',
          ),
        ],
        espaco: 8,
        idLayout: 'Grupo.noticias.lin.rodape',
      ),
    );
  }
}

class _LinhaNoticia extends StatefulWidget {
  const _LinhaNoticia({
    required this.noticia,
    required this.nova,
    required this.noticias,
    required this.aoAbrir,
  });
  final Noticia noticia;
  final bool nova;
  final Noticias noticias;
  final VoidCallback aoAbrir;

  @override
  State<_LinhaNoticia> createState() => _LinhaNoticiaState();
}

class _LinhaNoticiaState extends State<_LinhaNoticia> {
  bool _sobre = false;
  final _ancora = LayerLink();
  Timer? _espera;

  /// A prévia fica numa camada própria (OverlayEntry), e não num OverlayPortal da linha: a
  /// linha é redesenhada a cada hover dentro do painel (que já é um OverlayPortal), e
  /// reconstruir um OverlayPortal aninhado durante o layout disparava a asserção
  /// 'debugNeedsLayout' (tela vermelha no modo de desenvolvimento).
  OverlayEntry? _previa;

  void _mostrarPrevia() {
    if (_previa != null || !mounted) return;
    final n = widget.noticia;
    final noticias = widget.noticias;
    final entrada = OverlayEntry(
      builder: (_) => Positioned(
        left: 0,
        top: 0,
        child: CompositedTransformFollower(
          link: _ancora,
          showWhenUnlinked: false,
          targetAnchor: Alignment.topLeft,
          followerAnchor: Alignment.topRight,
          offset: const Offset(-16, -4),
          child: IgnorePointer(
            child: _PreviaNoticia(noticia: n, noticias: noticias),
          ),
        ),
      ),
    );
    _previa = entrada;
    Overlay.of(context).insert(entrada);
  }

  void _esconderPrevia() {
    final entrada = _previa;
    _previa = null;
    if (entrada == null) return;
    entrada.remove();
    entrada.dispose();
  }

  /// O mouse parado sobre a linha por um instante mostra a prévia (passar por cima não).
  void _entrou() {
    setState(() => _sobre = true);
    _espera?.cancel();
    _espera = Timer(const Duration(milliseconds: 450), () {
      if (mounted && _sobre) _mostrarPrevia();
    });
    // Já vai buscando o texto: quando a prévia aparecer, ele costuma estar pronto.
    if (!widget.noticia.documento)
      unawaited(widget.noticias.ler(widget.noticia.link));
  }

  void _saiu() {
    _espera?.cancel();
    _esconderPrevia();
    if (mounted) setState(() => _sobre = false);
  }

  @override
  void dispose() {
    _espera?.cancel();
    _esconderPrevia();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final esquema = Theme.of(context).colorScheme;
    final n = widget.noticia;
    final destaque = n.documento ? esquema.tertiary : esquema.primary;
    return CompositedTransformTarget(
      link: _ancora,
      child: _linha(context, esquema, n, destaque),
    );
  }

  Widget _linha(
    BuildContext context,
    ColorScheme esquema,
    Noticia n,
    Color destaque,
  ) => Gesto(
    cursor: SystemMouseCursors.click,
    aoTocar: () {
      _saiu();
      widget.aoAbrir();
    },
    aoEntrar: _entrou,
    aoSair: _saiu,
    child: Ct(
      margem: const EdgeInsets.symmetric(horizontal: 6),
      padding: const EdgeInsets.fromLTRB(10, 8, 10, 8),
      raio: BorderRadius.circular(8),
      cor: _sobre ? esquema.onSurface.withValues(alpha: 0.05) : null,
      idLayout: 'Noticias.linha',
      child: lin(
        [
          Ct(
            largura: 32,
            altura: 32,
            raio: BorderRadius.circular(16),
            cor: destaque.withValues(alpha: 0.12),
            alinhar: Alignment.center,
            idLayout: 'Noticias.linha.selo',
            child: Ico(
              n.documento
                  ? Icons.description_outlined
                  : Icons.campaign_outlined,
              tamanho: 17,
              cor: destaque,
              idLayout: 'Noticias.linha.icone',
            ),
          ),
          Expanded(
            child: col(
              [
                Tx(
                  n.titulo,
                  tam: Letra.texto,
                  peso: widget.nova ? FontWeight.w600 : null,
                  linhas: 2,
                  corte: TextOverflow.ellipsis,
                  // Sem dica: a prévia ao lado já mostra o título inteiro.
                  idLayout: 'Noticias.linha.titulo',
                ),
                Tx(
                  '${n.documento ? 'Documento técnico' : 'Notícia'} · ${quandoNoticia(n.data)}',
                  tam: Letra.apoio,
                  cor: esquema.onSurfaceVariant,
                  idLayout: 'Noticias.linha.data',
                ),
              ],
              espaco: 3,
              justa: true,
              idLayout: 'Grupo.noticias.col.linha',
            ),
          ),
          Ct(
            largura: 8,
            altura: 8,
            margem: const EdgeInsets.only(top: 6),
            raio: BorderRadius.circular(4),
            cor: widget.nova ? esquema.primary : Colors.transparent,
            dica: widget.nova ? 'Nova' : null,
            idLayout: 'Noticias.linha.ponto',
          ),
        ],
        espaco: Medida.espacoEntreCampos,
        cruzado: CrossAxisAlignment.start,
        idLayout: 'Grupo.noticias.lin.linha',
      ),
    ),
  );
}

// ------------------------------------------------------------------------------------------- //
// Prévia (mouse parado) e janela de leitura (clique)
// ------------------------------------------------------------------------------------------- //

/// Início do texto de uma notícia lida: o resumo do portal ou os primeiros parágrafos.
String resumoNoticia(Map<String, dynamic> lida, {int maximo = 320}) {
  final descricao = '${lida['descricao'] ?? ''}'.trim();
  final partes = <String>[if (descricao.isNotEmpty) descricao];
  if (partes.isEmpty) {
    for (final b in (lida['blocos'] as List? ?? const [])) {
      if (b is! Map || b['tipo'] == 'h') continue;
      final texto = (b['trechos'] as List? ?? const [])
          .map((t) => t is Map ? '${t['texto'] ?? ''}' : '')
          .join()
          .trim();
      if (texto.isEmpty) continue;
      partes.add(texto);
      if (partes.join(' ').length >= maximo) break;
    }
  }
  final tudo = partes.join(' ');
  if (tudo.length <= maximo) return tudo;
  final corte = tudo.lastIndexOf(' ', maximo);
  return '${tudo.substring(0, corte > maximo ~/ 2 ? corte : maximo).trimRight()}…';
}

const _larguraPrevia = 340.0;

class _PreviaNoticia extends StatelessWidget {
  const _PreviaNoticia({required this.noticia, required this.noticias});
  final Noticia noticia;
  final Noticias noticias;

  @override
  Widget build(BuildContext context) {
    final esquema = Theme.of(context).colorScheme;
    final n = noticia;
    Widget corpo(String texto, {bool apagado = false}) => Tx(
      texto,
      tam: Letra.texto,
      cor: apagado ? esquema.onSurfaceVariant : null,
      idLayout: 'Noticias.previa.texto',
    );
    return Material(
      type: MaterialType.transparency,
      child: Ct(
        largura: _larguraPrevia,
        padding: const EdgeInsets.fromLTRB(16, 14, 16, 14),
        cor: esquema.surface,
        raio: BorderRadius.circular(10),
        borda: Border.all(color: esquema.outlineVariant.withValues(alpha: 0.6)),
        sombra: const [
          BoxShadow(
            color: Color(0x22000000),
            blurRadius: 18,
            offset: Offset(0, 6),
          ),
        ],
        idLayout: 'Noticias.previa',
        child: col(
          [
            Tx(
              n.titulo,
              tam: Letra.texto,
              peso: FontWeight.w600,
              idLayout: 'Noticias.previa.titulo',
            ),
            Tx(
              '${n.documento ? 'Documento técnico' : 'Notícia'} · ${quandoNoticia(n.data)}',
              tam: Letra.apoio,
              cor: esquema.onSurfaceVariant,
              idLayout: 'Noticias.previa.data',
            ),
            if (n.documento)
              corpo(
                'Arquivo publicado no portal da NFS-e (layout, esquema XSD, manual ou Nota Técnica).',
              )
            else
              FutureBuilder<Map<String, dynamic>>(
                future: noticias.ler(n.link),
                builder: (context, f) {
                  if (f.connectionState != ConnectionState.done) {
                    return lin(
                      [
                        anel(tamanho: 14, traco: 2),
                        corpo('Carregando a prévia…', apagado: true),
                      ],
                      espaco: 8,
                      justa: true,
                      idLayout: 'Grupo.noticias.lin.previaCarregando',
                    );
                  }
                  final resumo = f.hasData ? resumoNoticia(f.data!) : '';
                  return corpo(
                    resumo.isEmpty ? 'Prévia indisponível.' : resumo,
                    apagado: resumo.isEmpty,
                  );
                },
              ),
          ],
          espaco: 8,
          justa: true,
          idLayout: 'Grupo.noticias.col.previa',
        ),
      ),
    );
  }
}

/// A janela com a notícia inteira (ou os detalhes de um documento).
void abrirNoticia(App app, Noticias noticias, Noticia n) {
  final d = Dialogo(
    // Documento só tem o título e um aviso curto: janela pequena.
    largura: n.documento ? 460 : 720,
    marcador: 'noticia',
    titulo: (_) => app.tituloComX(
      Tx(
        n.titulo,
        tam: Letra.titulo,
        peso: FontWeight.w600,
        idLayout: 'Noticias.leitor.titulo',
      ),
    ),
    conteudo: (_) => _LeitorNoticia(app: app, noticias: noticias, noticia: n),
    acoes: (_) => [
      Botao(
        'Abrir no gov.br',
        icone: Icons.open_in_new,
        aoClicar: () => abrirUrl(app, n.link),
        idLayout: 'Noticias.leitor.botaoAbrir',
      ),
    ],
    idLayout: 'Janela.noticias.leitor',
  );
  app.mostrarDialogo(d);
}

class _LeitorNoticia extends StatefulWidget {
  const _LeitorNoticia({
    required this.app,
    required this.noticias,
    required this.noticia,
  });
  final App app;
  final Noticias noticias;
  final Noticia noticia;

  @override
  State<_LeitorNoticia> createState() => _LeitorNoticiaState();
}

class _LeitorNoticiaState extends State<_LeitorNoticia> {
  late Future<Map<String, dynamic>> _lida;
  final _toques = <TapGestureRecognizer>[];

  @override
  void initState() {
    super.initState();
    _lida = widget.noticia.documento
        ? Future.value(const {})
        : widget.noticias.ler(widget.noticia.link);
  }

  @override
  void dispose() {
    for (final t in _toques) {
      t.dispose();
    }
    super.dispose();
  }

  List<TextSpan> _trechos(Object? lista, ColorScheme esquema) => [
    for (final t in (lista as List? ?? const []))
      if (t is Map)
        TextSpan(
          text: '${t['texto'] ?? ''}',
          style: TextStyle(
            fontWeight: t['negrito'] == true ? FontWeight.w600 : null,
            color: t['link'] != null ? esquema.primary : null,
            decoration: t['link'] != null ? TextDecoration.underline : null,
          ),
          mouseCursor: t['link'] != null ? SystemMouseCursors.click : null,
          recognizer: t['link'] == null
              ? null
              : (TapGestureRecognizer()
                      ..onTap = () => abrirUrl(widget.app, '${t['link']}'))
                    .also(_toques.add),
        ),
  ];

  Widget _bloco(Map b, ColorScheme esquema) {
    final trechos = _trechos(b['trechos'], esquema);
    switch (b['tipo']) {
      case 'h':
        return Ct(
          padding: const EdgeInsets.only(top: 6),
          child: Tx(
            '',
            tam: Letra.subtitulo,
            peso: FontWeight.w600,
            trechos: trechos,
            idLayout: 'Noticias.leitor.intertitulo',
          ),
        );
      case 'li':
        return lin(
          [
            Tx('•', tam: Letra.campo, idLayout: 'Noticias.leitor.marcador'),
            Expanded(
              child: Tx(
                '',
                tam: Letra.campo,
                trechos: trechos,
                idLayout: 'Noticias.leitor.item',
              ),
            ),
          ],
          espaco: 8,
          cruzado: CrossAxisAlignment.start,
          idLayout: 'Grupo.noticias.lin.item',
        );
      case 'aviso':
        return Ct(
          padding: const EdgeInsets.all(12),
          cor: corAviso.withValues(alpha: 0.10),
          raio: BorderRadius.circular(8),
          borda: Border.all(color: corAviso.withValues(alpha: 0.35)),
          idLayout: 'Noticias.leitor.aviso',
          child: lin(
            [
              Ico(
                Icons.info_outline,
                tamanho: 18,
                cor: corAviso,
                idLayout: 'Noticias.leitor.avisoIcone',
              ),
              Expanded(
                child: Tx(
                  '',
                  tam: Letra.campo,
                  trechos: trechos,
                  idLayout: 'Noticias.leitor.avisoTexto',
                ),
              ),
            ],
            espaco: 10,
            cruzado: CrossAxisAlignment.start,
            idLayout: 'Grupo.noticias.lin.aviso',
          ),
        );
      default:
        return Tx(
          '',
          tam: Letra.campo,
          trechos: trechos,
          idLayout: 'Noticias.leitor.paragrafo',
        );
    }
  }

  @override
  Widget build(BuildContext context) {
    final esquema = Theme.of(context).colorScheme;
    final n = widget.noticia;
    final altura = (MediaQuery.sizeOf(context).height * 0.62).clamp(
      220.0,
      620.0,
    );
    Widget aviso(IconData icone, String texto, {Widget? acao}) => Ct(
      padding: const EdgeInsets.symmetric(vertical: 28),
      alinhar: Alignment.center,
      child: col(
        [
          Ico(
            icone,
            tamanho: 28,
            cor: esquema.onSurfaceVariant,
            idLayout: 'Noticias.leitor.estadoIcone',
          ),
          Tx(
            texto,
            tam: Letra.texto,
            alinhar: TextAlign.center,
            cor: esquema.onSurfaceVariant,
            idLayout: 'Noticias.leitor.estado',
          ),
          ?acao,
        ],
        espaco: 10,
        justa: true,
        cruzado: CrossAxisAlignment.center,
        idLayout: 'Grupo.noticias.col.leitorEstado',
      ),
    );
    final dados = lin(
      [
        Ico(
          n.documento ? Icons.description_outlined : Icons.campaign_outlined,
          tamanho: 16,
          cor: n.documento ? esquema.tertiary : esquema.primary,
          idLayout: 'Noticias.leitor.tipoIcone',
        ),
        Tx(
          '${n.documento ? 'Documento técnico' : 'Notícia'} · ${quandoNoticia(n.data)} · gov.br/nfse',
          tam: Letra.apoio,
          cor: esquema.onSurfaceVariant,
          idLayout: 'Noticias.leitor.data',
        ),
      ],
      espaco: 6,
      justa: true,
      idLayout: 'Grupo.noticias.lin.leitorData',
    );
    // Documento: só a descrição curta, sem a altura da notícia.
    if (n.documento) {
      return col(
        [
          dados,
          Tx(
            'Arquivo publicado no portal da NFS-e (layout, esquema XSD, manual ou Nota Técnica). Use "Abrir no gov.br" para ver e baixar.',
            tam: Letra.texto,
            cor: esquema.onSurfaceVariant,
            idLayout: 'Noticias.leitor.documento',
          ),
        ],
        espaco: 10,
        justa: true,
        idLayout: 'Grupo.noticias.col.leitorDocumento',
      );
    }
    return SizedBox(
      height: altura,
      child: col(
        [
          dados,
          divisor(altura: 1),
          Expanded(
            child: FutureBuilder<Map<String, dynamic>>(
              future: _lida,
              builder: (context, f) {
                if (f.connectionState != ConnectionState.done) {
                  return Center(child: anel(tamanho: 22, traco: 2.5));
                }
                final blocos = (f.data?['blocos'] as List? ?? const [])
                    .whereType<Map>()
                    .toList();
                final descricao = '${f.data?['descricao'] ?? ''}'.trim();
                if (f.hasError || (blocos.isEmpty && descricao.isEmpty)) {
                  return aviso(
                    Icons.cloud_off_outlined,
                    'Não foi possível carregar o texto desta notícia agora. Tente de novo ou use "Abrir no gov.br" para lê-la no navegador.',
                    acao: Botao.contorno(
                      'Tentar de novo',
                      icone: Icons.refresh,
                      aoClicar: () => setState(
                        () => _lida = widget.noticias.ler(n.link),
                      ),
                      idLayout: 'Noticias.leitor.botaoTentar',
                    ),
                  );
                }
                return SelectionArea(
                  child: SingleChildScrollView(
                    primary: false,
                    padding: const EdgeInsets.only(
                      right: 12,
                      top: 4,
                      bottom: 8,
                    ),
                    child: col(
                      [
                        if (descricao.isNotEmpty)
                          Tx(
                            descricao,
                            tam: Letra.campo,
                            italico: true,
                            cor: esquema.onSurfaceVariant,
                            idLayout: 'Noticias.leitor.descricao',
                          ),
                        for (final b in blocos) _bloco(b, esquema),
                      ],
                      espaco: 12,
                      justa: true,
                      idLayout: 'Grupo.noticias.col.leitor',
                    ),
                  ),
                );
              },
            ),
          ),
        ],
        espaco: 12,
        idLayout: 'Grupo.noticias.col.leitorJanela',
      ),
    );
  }
}

extension on TapGestureRecognizer {
  TapGestureRecognizer also(void Function(TapGestureRecognizer) fazer) {
    fazer(this);
    return this;
  }
}
