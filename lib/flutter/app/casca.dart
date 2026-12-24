/// A casca do programa: três camadas FIXAS — telas, janelas e avisos do rodapé — e, na
/// camada das telas, o topo (prestador, usuários, registros, menu do usuário), a faixa do
/// ambiente, o trilho lateral e a tela à vista.
library;

import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../kit/flet.dart';
import '../kit/formatos.dart' show diaBr;
import '../kit/tabela.dart' show estiloBotaoDaLinha;
import '../tema.dart';
import '../telas/municipios.dart' show aquecerMunicipios;
import '../telas/cofre.dart';
import '../telas/clientes.dart';
import '../telas/config.dart';
import '../telas/consultar.dart';
import '../telas/dashboard.dart';
import '../telas/emitir.dart';
import '../telas/lotes.dart';
import '../telas/pagamentos.dart';
import 'ajuda.dart';
import 'app.dart';
import 'atualizacao.dart';
import 'codigo_autorizacao.dart';
import 'indicador_conexao_cliente.dart';
import 'menu_usuario.dart';
import 'noticias.dart';
import 'prestador_novo.dart';
import 'registros.dart';
import 'relogio.dart';
import 'usuarios.dart';

class Casca extends StatefulWidget {
  const Casca({super.key, required this.app});
  final App app;

  @override
  State<Casca> createState() => _CascaState();
}

class _CascaState extends State<Casca> {
  App get app => widget.app;

  // As telas nascem uma vez e ficam montadas: a navegação só alterna a que está à vista.
  late final Widget _telas = _Telas(app: app);
  late bool _semAnterior;

  void _acessoMudou() {
    if (!mounted || _semAnterior == app.semPrestador) return;
    setState(() => _semAnterior = app.semPrestador);
    if (!_semAnterior) {
      aquecerCatalogos(context);
      aquecerMunicipios();
    }
  }

  @override
  void initState() {
    super.initState();
    // Sessão nova: as telas entram inteiras no log da primeira vez que aparecem.
    Trilha.novaSessao();
    Trilha.tela = App.nomesTelas[app.navAtual];
    // O nível do log (e com ele a trilha) é conferido ao entrar e de tempos em tempos: no
    // modo cliente, quem muda é o servidor.
    unawaited(lerNivelDoLog());
    _semAnterior = app.semPrestador;
    app.tiqueCasca.addListener(_acessoMudou);
    HardwareKeyboard.instance.addHandler(_tecla);
    GestureBinding.instance.pointerRouter.addGlobalRoute(_ponteiro);
    // Com o programa já na tela e parado: o que as listas grandes (catálogos de serviço,
    // municípios) precisam ter pronto é preparado de antemão, aos poucos.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      // Versão nova: 5 s depois do login e, com o programa aberto, de tempos em tempos. O
      // núcleo só vai ao GitHub quando é hora pela frequência escolhida (ao abrir o programa,
      // 1 h, 6 h ou 1 dia); "ao abrir o programa" procura só na entrada.
      void procurar({bool aoEntrar = false}) {
        procurarAtualizacao(app, automatica: true, aoEntrar: aoEntrar);
        app.agendar(const Duration(minutes: 15), procurar);
      }

      app.agendar(const Duration(seconds: 5), () => procurar(aoEntrar: true));
      // Notícias da NFS-e: a primeira consulta sai alguns segundos depois e repete de 6 em 6 h.
      unawaited(Noticias.de(app).iniciar());
      void conferirNivel() {
        unawaited(lerNivelDoLog());
        app.agendar(const Duration(minutes: 5), conferirNivel);
      }

      app.agendar(const Duration(minutes: 5), conferirNivel);
      app.agendar(
        const Duration(seconds: 12),
        () => oferecerConcluirAtualizacao(app),
      );
      // Conta sem código de autorização (anterior a ele, ou o master recém-criado): convite.
      app.agendar(
        const Duration(milliseconds: 800),
        () => unawaited(pedirCodigoSeFaltar(app)),
      );
      // Certificados vencendo (de todos os prestadores que o usuário vê): logo depois de
      // entrar e, com o programa aberto, a cada 6 h (o prazo corre de um dia para o outro).
      void certificados() {
        unawaited(app.conferirCertificados());
        app.agendar(const Duration(hours: 6), certificados);
      }

      app.agendar(const Duration(seconds: 3), certificados);
      // Data e hora: a nota leva as do relógio de quem a monta. Confere ao entrar e de hora em
      // hora; com o relógio errado, a faixa avisa.
      app.relogio.iniciar();
      // Backup automático: confere de tempos em tempos e só roda vencido e com o programa
      // parado (no Modo Cliente, não roda: os bancos são do servidor).
      void backup() {
        unawaited(app.backupAutomatico());
        // A cada minuto: o horário marcado sai na hora (a conferência só pergunta ao núcleo
        // com o programa parado).
        app.agendar(const Duration(minutes: 1), backup);
      }

      app.agendar(App.paradoParaBackup + const Duration(seconds: 30), backup);
      if (app.prestador.isEmpty) return;
      app.atualizarLotesPendentes();
      final dono = app.prestador;
      unawaited(() async {
        try {
          final r = await chamar<Object?>('cofre.reconciliar_substituicoes', {
            'dono': dono,
            'recuperar_envios': true,
          });
          if (mounted &&
              app.viva &&
              dono == app.prestador &&
              r is Map &&
              (r['recuperadas'] as num? ?? 0) > 0) {
            app.refazerAvisoFila?.call();
            app.notasMudaram();
          }
        } catch (e) {
          registrar(
            'Conferência de substituições pendente: $e',
            nivel: 'warning',
          );
        }
      }());
      chamar<Object?>('pdf.aquecer_danfse').catchError((Object _) => null);
      chamar<Object?>('emissao.aquecer').catchError((Object _) => null);
      aquecerCatalogos(context);
      aquecerMunicipios();
    });
  }

  @override
  void dispose() {
    app.tiqueCasca.removeListener(_acessoMudou);
    HardwareKeyboard.instance.removeHandler(_tecla);
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_ponteiro);
    super.dispose();
  }

  /// Tecla, clique e rolagem contam como uso do programa (o backup automático espera o
  /// programa parado). Só observam: nada é consumido.
  bool _tecla(KeyEvent _) {
    app.marcarAtividade();
    return false;
  }

  void _ponteiro(PointerEvent e) {
    if (e is PointerDownEvent || e is PointerScrollEvent) app.marcarAtividade();
  }

  @override
  Widget build(BuildContext context) {
    final camadaApp = _comPrestador();
    return Stack(
      clipBehavior: Clip.hardEdge,
      children: [
        // O fundo geral é um elemento próprio, sem filhos.
        Positioned.fill(
          child: ValueListenableBuilder<String?>(
            valueListenable: app.fundoPrevia,
            builder: (context, previa, _) =>
                Ct(cor: corHex(previa ?? aparenciaAtual.fundo)),
          ),
        ),
        Positioned.fill(
          child: ValueListenableBuilder<int>(
            valueListenable: app.tiqueDialogos,
            // Com janela aberta, nada do programa de trás recebe foco nem clique.
            builder: (context, _, filho) => ExcludeFocus(
              excluding: app.dialogos.isNotEmpty,
              child: Travar(se: app.dialogos.isNotEmpty, child: filho!),
            ),
            child: Container(child: camadaApp),
          ),
        ),
        Positioned.fill(child: _CamadaDialogos(app: app)),
        // Os avisos já vão para o log, cada um com o seu texto (app.toast).
        Positioned(
          left: 14,
          right: 14,
          bottom: 14,
          child: ForaDaTrilha(child: _Avisos(app: app)),
        ),
      ],
    );
  }

  Widget _topo(List<Widget> filhos) => SecaoNaTrilha(
    chave: 'barra',
    nome: 'Barra do programa',
    child: Ct(
      padding: const EdgeInsets.fromLTRB(16, 10, 16, 6),
      child: lin(filhos, idLayout: 'Grupo.casca.lin.1'),
    ),
  );

  Widget _comPrestador() => col(
    [
      _topo([
        Expanded(
          child: lin(
            [
              Flexible(
                child: ListenableBuilder(
                  listenable: app.tiqueCasca,
                  builder: (context, _) => ListaSuspensa(
                    estado: app.ddPrestador,
                    rotulo: 'Prestador',
                    largura: TamanhosNavegacao.campoPrestador.largura!,
                    desabilitado: app.ddPrestadorTravado,
                    aoSelecionar: app.aoEscolherPrestador,
                    altura: TamanhosNavegacao.campoPrestador.altura,
                    idLayout: 'TamanhosNavegacao.campoPrestador',
                  ),
                ),
              ),
              BotaoIcone(
                Icons.add_business,
                dica: 'Adicionar prestador',
                aoClicar: () => abrirNovoPrestador(app),
                largura: TamanhosNavegacao.botaoAdicionarPrestador.largura,
                altura: TamanhosNavegacao.botaoAdicionarPrestador.altura,
                idLayout: 'TamanhosNavegacao.botaoAdicionarPrestador',
              ),
              BotaoIcone(
                Icons.group,
                dica: 'Usuários',
                aoClicar: () => abrirUsuarios(app),
                largura: TamanhosNavegacao.botaoUsuarios.largura,
                altura: TamanhosNavegacao.botaoUsuarios.altura,
                idLayout: 'TamanhosNavegacao.botaoUsuarios',
              ),
              if (app.semPrestador)
                BotaoIcone(
                  Icons.add_link,
                  dica: 'Liberar prestadores',
                  aoClicar: () => gerirPrestadores(app, app.usuario),
                  idLayout: 'Casca.botaoLiberarPrestadores',
                ),
            ],
            idLayout: 'Grupo.casca.prestadorTopo',
          ),
        ),
        BotaoAtualizacao(app: app),
        if (app.sairDoServidor != null)
          lin(
            [
              ListenableBuilder(
                listenable: app.tiqueCasca,
                builder: (_, _) => IndicadorConexaoCliente(
                  canal: Nucleo.servidor,
                  situacao: Nucleo.servidor?.situacao,
                ),
              ),
              BotaoNoticias(app: app),
              BotaoRegistros(app: app),
            ],
            justa: true,
            idLayout: 'Grupo.casca.registrosCliente',
          )
        else ...[
          BotaoNoticias(app: app),
          BotaoRegistros(app: app),
        ],
        MenuUsuario(app: app),
      ]),
      ValueListenableBuilder<int>(
        valueListenable: app.tiqueCasca,
        builder: (context, _, _) => app.prestador.isEmpty
            ? const SizedBox.shrink()
            : app.faixaLisa
            ? _faixaLisa()
            : _faixaAmbiente(),
      ),
      FaixaRelogio(app: app),
      ValueListenableBuilder<int>(
        valueListenable: app.tiqueCertificados,
        builder: (context, _, _) => app.avisoCertificado
            ? _faixaCertificado()
            : const SizedBox.shrink(),
      ),
      Expanded(
        child: lin(
          [
            SecaoNaTrilha(
              chave: 'trilho',
              nome: 'Menu lateral',
              child: _Trilho(app: app),
            ),
            divisorVertical(largura: 1),
            Expanded(
              child: Ct(padding: const EdgeInsets.all(20), child: _telas),
            ),
          ],
          cruzado: CrossAxisAlignment.start,
          idLayout: 'Grupo.casca.lin.2',
        ),
      ),
    ],
    espaco: 0,
    idLayout: 'Grupo.casca.col.3',
  );

  Widget _faixaAmbiente() {
    final producao = app.ambiente == ambProducao;
    return SecaoNaTrilha(
      chave: 'barra',
      nome: 'Barra do programa',
      child: _faixa(producao),
    );
  }

  /// A faixa de produção sem o aviso: a cor do fundo um tom mais escura, e mais fina que a outra.
  /// Acompanha a Personalização na hora, inclusive durante a edição.
  Widget _faixaLisa() => ValueListenableBuilder<String?>(
    valueListenable: app.fundoPrevia,
    builder: (context, previa, _) => Ct(
      cor: corFaixaLisa(corHex(previa ?? aparenciaAtual.fundo)),
      altura: TamanhosNavegacao.faixaLisa.altura,
      idLayout: TamanhosNavegacao.faixaLisa.id,
    ),
  );

  Widget _faixa(bool producao) {
    return Ct(
      padding: const EdgeInsets.fromLTRB(16, 10, 16, 10),
      cor: producao ? Colors.green.shade700 : Colors.red.shade700,
      child: lin([
        Icon(
          producao ? Icons.verified : Icons.science_outlined,
          color: Colors.white,
        ),
        Tx(
          'AMBIENTE: ${producao ? 'PRODUÇÃO' : 'HOMOLOGAÇÃO'}',
          tam: Letra.subtitulo,
          peso: FontWeight.bold,
          cor: Colors.white,
          largura: TamanhosNavegacao
              .rotuloAMBIENTEProducaoPRODUCAOHOMOLOGACAO
              .largura,
          altura: TamanhosNavegacao
              .rotuloAMBIENTEProducaoPRODUCAOHOMOLOGACAO
              .altura,
          idLayout:
              'TamanhosNavegacao.rotuloAMBIENTEProducaoPRODUCAOHOMOLOGACAO',
        ),
      ], idLayout: 'Grupo.casca.lin.3'),
    );
  }

  /// Faixa do aviso de certificado vencendo (ou vencido), abaixo da do ambiente.
  Widget _faixaCertificado() {
    final lista = app.certVencendo;
    final primeiro = lista.first;
    final texto = lista.length == 1
        ? 'O certificado de ${_quemCertificado(primeiro)} ${_quandoVence(primeiro)}.'
        : '${lista.length} certificados precisam de renovação. O primeiro: '
              '${_quemCertificado(primeiro)}, que ${_quandoVence(primeiro)}.';
    return SecaoNaTrilha(
      chave: 'aviso-certificado',
      nome: 'Aviso de certificado vencendo',
      child: Ct(
        padding: const EdgeInsets.fromLTRB(16, 2, 8, 2),
        cor: corAviso,
        idLayout: 'Casca.faixaCertificado',
        child: lin(
          [
            Ico(
              _vencido(primeiro) ? Icones.validade : Icons.warning_amber_rounded,
              cor: Colors.white,
              idLayout: 'Casca.faixaCertificado.icone',
            ),
            Expanded(
              child: Tx(
                texto,
                cor: Colors.white,
                peso: FontWeight.w600,
                linhas: 2,
                corte: TextOverflow.ellipsis,
                dica: texto,
                largura: TamanhosAvisoCertificado.rotuloFaixa.largura,
                altura: TamanhosAvisoCertificado.rotuloFaixa.altura,
                idLayout: 'TamanhosAvisoCertificado.rotuloFaixa',
              ),
            ),
            Botao.texto(
              'Ver detalhes',
              cor: Colors.white,
              dica: 'Mostra os certificados que vencem em até ${App.diasAvisoCertificado} dias ou já venceram',
              aoClicar: () => abrirAvisoCertificados(app),
              largura: TamanhosAvisoCertificado.botaoVer.largura,
              altura: TamanhosAvisoCertificado.botaoVer.altura,
              idLayout: 'TamanhosAvisoCertificado.botaoVer',
            ),
            BotaoIcone(
              Icons.close,
              cor: Colors.white,
              dica: 'Esconder o aviso até o programa ser aberto de novo',
              aoClicar: app.dispensarAvisoCertificado,
              estilo: estiloBotaoDaLinha,
              largura: TamanhosAvisoCertificado.botaoDispensar.largura,
              altura: TamanhosAvisoCertificado.botaoDispensar.altura,
              idLayout: 'TamanhosAvisoCertificado.botaoDispensar',
            ),
          ],
          espaco: 8,
          idLayout: 'Grupo.casca.faixaCertificado',
        ),
      ),
    );
  }
}

// ------------------------------------------------------------------------------------------- //
// Aviso de certificado vencendo
// ------------------------------------------------------------------------------------------- //
bool _vencido(Map c) => ((c['dias_restantes'] as num?) ?? 0) < 0;

/// "EMPRESA" ou "EMPRESA (procurador FULANO)".
String _quemCertificado(Map c) {
  final nome = '${c['nome'] ?? ''}';
  final procurador = '${c['procurador'] ?? ''}';
  if (procurador.isEmpty) return nome;
  final titular = '${c['titular'] ?? ''}'.trim();
  return '$nome (procurador ${titular.isEmpty ? formatarDocumento(procurador) : titular})';
}

/// "vence em 12 dias (19/12/2026)", "vence amanhã (…)", "vence hoje (…)", "venceu em 01/12/2026".
String _quandoVence(Map c) {
  final dias = ((c['dias_restantes'] as num?) ?? 0).toInt();
  final data = diaBr(DateTime.tryParse('${c['not_after'] ?? ''}')?.toLocal());
  final quando = data.isEmpty ? '' : ' ($data)';
  if (dias < 0) return data.isEmpty ? 'já venceu' : 'venceu em $data';
  if (dias == 0) return 'vence hoje$quando';
  if (dias == 1) return 'vence amanhã$quando';
  return 'vence em $dias dias$quando';
}

/// Janela com todos os certificados vencendo ou vencidos, cada um com o atalho para o cartão.
void abrirAvisoCertificados(App app) {
  app.mostrarDialogo(
    Dialogo(
      titulo: (_) => textoTitulo('Certificados vencendo'),
      largura: 640,
      conteudo: (context) => col(
        [
          // Uma chave por certificado: as linhas repetem o mesmo idLayout.
          for (final c in app.certVencendo)
            KeyedSubtree(
              key: ValueKey('certificado:${c['prestador']}:${c['procurador']}:${c['cert_name']}'),
              child: _linhaCertificado(context, app, c),
            ),
          Tx(
            'Renove o certificado com a autoridade certificadora e importe o arquivo novo em Configurações › Certificado: o aviso daquele certificado some na hora.',
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            largura: TamanhosAvisoCertificado.rotuloExplicacao.largura,
            altura: TamanhosAvisoCertificado.rotuloExplicacao.altura,
            idLayout: 'TamanhosAvisoCertificado.rotuloExplicacao',
          ),
        ],
        espaco: 12,
        idLayout: 'Grupo.casca.avisoCertificado',
      ),
      acoes: (_) => [
        Botao.texto(
          'Esconder até reabrir',
          dica: 'O aviso volta ao abrir o programa de novo, ou antes, se outro certificado entrar na lista',
          aoClicar: () {
            app.fecharDialogo();
            app.dispensarAvisoCertificado();
          },
          largura: TamanhosAvisoCertificado.botaoDispensarSessao.largura,
          altura: TamanhosAvisoCertificado.botaoDispensarSessao.altura,
          idLayout: 'TamanhosAvisoCertificado.botaoDispensarSessao',
        ),
        Botao(
          'Fechar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosAvisoCertificado.botaoFechar.largura,
          altura: TamanhosAvisoCertificado.botaoFechar.altura,
          idLayout: 'TamanhosAvisoCertificado.botaoFechar',
        ),
      ],
      idLayout: 'Janela.casca.avisoCertificado',
    ),
  );
}

Widget _linhaCertificado(BuildContext context, App app, Map<String, dynamic> c) {
  final doc = '${c['prestador'] ?? ''}';
  final nome = '${c['nome'] ?? ''}';
  final atual = doc == app.prestador;
  final vencido = _vencido(c);
  final cor = vencido ? Theme.of(context).colorScheme.error : corAviso;
  final procurador = '${c['procurador'] ?? ''}';
  final titular = '${c['titular'] ?? ''}'.trim();
  final tipo = procurador.isEmpty
      ? 'Certificado próprio'
      : 'Procurador: ${titular.isEmpty ? formatarDocumento(procurador) : titular}';
  final situacao = '$tipo · ${_quandoVence(c)}';
  return lin(
    [
      Ico(
        vencido ? Icones.validade : Icons.warning_amber_rounded,
        cor: cor,
        idLayout: 'Casca.avisoCertificado.icone',
      ),
      Expanded(
        child: col(
          [
            Tx(
              nome,
              peso: FontWeight.w600,
              linhas: 1,
              corte: TextOverflow.ellipsis,
              dica: nome,
              largura: TamanhosAvisoCertificado.rotuloNome.largura,
              altura: TamanhosAvisoCertificado.rotuloNome.altura,
              idLayout: 'TamanhosAvisoCertificado.rotuloNome',
            ),
            Tx(
              situacao,
              tam: Letra.apoio,
              cor: cor,
              linhas: 2,
              corte: TextOverflow.ellipsis,
              dica: situacao,
              largura: TamanhosAvisoCertificado.rotuloSituacao.largura,
              altura: TamanhosAvisoCertificado.rotuloSituacao.altura,
              idLayout: 'TamanhosAvisoCertificado.rotuloSituacao',
            ),
          ],
          espaco: 2,
          idLayout: 'Grupo.casca.avisoCertificado.textos',
        ),
      ),
      Botao.contorno(
        atual ? 'Abrir' : 'Trocar e abrir',
        icone: atual ? Icons.verified_user_outlined : Icons.swap_horiz,
        dica: atual
            ? 'Abre Configurações › Certificado'
            : 'Troca o prestador ativo para $nome e abre Configurações › Certificado',
        aoClicar: () async {
          app.fecharDialogo();
          if (!atual && !await app.trocarPrestador(doc)) return;
          app.abrirCertificados?.call();
        },
        largura: TamanhosAvisoCertificado.botaoAbrir.largura,
        altura: TamanhosAvisoCertificado.botaoAbrir.altura,
        idLayout: 'TamanhosAvisoCertificado.botaoAbrir',
      ),
    ],
    espaco: Medida.espacoEntreCampos,
    idLayout: 'Grupo.casca.avisoCertificado.linha',
  );
}

/// As telas ficam montadas. Só a da vez aparece, recebe foco e anima.
class _Telas extends StatelessWidget {
  const _Telas({required this.app});
  final App app;

  @override
  Widget build(BuildContext context) {
    final telas = <Widget>[
      TelaEmitir(app: app),
      TelaClientes(app: app),
      TelaConsultar(app: app),
      TelaConfig(app: app),
      TelaCofre(app: app),
      TelaLotes(app: app),
      TelaDashboard(app: app),
      if (App.pagamentosDisponiveis)
        TelaPagamentos(app: app)
      else
        const SizedBox.shrink(),
    ];
    return ValueListenableBuilder<int>(
      valueListenable: app.tiqueCasca,
      builder: (context, _, _) => Stack(
        fit: StackFit.expand,
        children: [
          for (var i = 0; i < telas.length; i++)
            Offstage(
              offstage: app.navAtual != i,
              child: TickerMode(
                enabled: app.navAtual == i || app.navSaindo == i,
                child: ExcludeFocus(
                  excluding: app.navAtual != i,
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      if (i == 3 || i == 4 || app.prestador.isNotEmpty)
                        Visibility(
                          visible: app.temPermissao(App.modulosNavegacao[i]),
                          maintainState: true,
                          child: TravaDaVez(
                            aVista: app.navAtual == i,
                            child: telas[i],
                          ),
                        ),
                      if (app.navAtual == i &&
                          !app.temPermissao(App.modulosNavegacao[i]))
                        AcessoRestrito(aoAutorizar: () => app.irPara(i)),
                    ],
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

// --------------------------------------------------------------------------- //
// Trilho lateral
// --------------------------------------------------------------------------- //
class _Trilho extends StatefulWidget {
  const _Trilho({required this.app});
  final App app;

  @override
  State<_Trilho> createState() => _TrilhoState();
}

class _TrilhoState extends State<_Trilho> {
  // Medidas do trilho com rótulo sempre visível: respiro de 8 em cima; cada destino =
  // pílula de 32 + 4 + rótulo de 16 + 12 = 64.
  static const _topo = 8.0;
  static const _destinoH = 64.0;
  static const _alinhamentoGrupo = -0.9;

  /// Qual botão do rodapé do trilho está sob o mouse ('config', 'ajuda' ou nenhum).
  String _pairando = '';

  App get app => widget.app;

  /// Os botões do rodapé do trilho: Configurações e, abaixo, Ajuda.
  Widget _rodape(BuildContext context) => col(
    [
      _botaoRodape(
        context,
        id: 'config',
        selecionado: app.navAtual == 3,
        icone: Icons.settings_outlined,
        iconeSel: Icons.settings,
        rotulo: 'Configurações',
        tamanho: TamanhosNavegacao.rotuloConfiguracoes,
        aoTocar: () => app.irPara(3),
      ),
      _botaoRodape(
        context,
        id: 'ajuda',
        selecionado: false,
        icone: Icones.ajuda,
        iconeSel: Icons.help,
        rotulo: 'Ajuda',
        tamanho: TamanhosNavegacao.rotuloAjuda,
        aoTocar: () => abrirAjuda(app),
      ),
    ],
    espaco: 0,
    cruzado: CrossAxisAlignment.center,
    idLayout: 'Grupo.casca.col.rodape',
  );

  Widget _botaoRodape(
    BuildContext context, {
    required String id,
    required bool selecionado,
    required IconData icone,
    required IconData iconeSel,
    required String rotulo,
    required Tamanho tamanho,
    required VoidCallback aoTocar,
  }) {
    final esquema = Theme.of(context).colorScheme;
    final Color? fundo = selecionado
        ? esquema.secondaryContainer
        : (_pairando == id ? comOpacidade(Colors.indigo, 0.10) : null);
    return Gesto(
      cursor: SystemMouseCursors.click,
      aoTocar: aoTocar,
      aoEntrar: () => setState(() => _pairando = id),
      aoSair: () => setState(() {
        if (_pairando == id) _pairando = '';
      }),
      child: Ct(
        padding: const EdgeInsets.fromLTRB(8, 0, 8, 0),
        child: col(
          [
            Ct(
              largura: 56,
              altura: 32,
              raio: BorderRadius.circular(16),
              alinhar: Alignment.center,
              cor: fundo,
              child: Icon(
                selecionado ? iconeSel : icone,
                size: 24,
                color: selecionado
                    ? esquema.onSecondaryContainer
                    : esquema.onSurfaceVariant,
              ),
            ),
            const Ct(altura: 4),
            // Rótulo em onSurface nos dois estados, como os destinos.
            Tx(
              rotulo,
              tema: (t) => t.labelMedium,
              cor: esquema.onSurface,
              semQuebra: true,
              largura: tamanho.largura,
              altura: tamanho.altura,
              idLayout: tamanho.id,
            ),
            const Ct(altura: 12),
          ],
          espaco: 0,
          justa: true,
          cruzado: CrossAxisAlignment.center,
          idLayout: 'Grupo.casca.col.4.$id',
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int>(
    valueListenable: app.tiqueCasca,
    builder: (context, _, _) {
      final destinos = [
        (Icons.space_dashboard_outlined, Icons.space_dashboard, 'Dashboard'),
        (Icons.receipt_long_outlined, Icons.receipt_long, 'Emitir'),
        (Icons.library_books_outlined, Icons.library_books, 'Emitir em Lote'),
        (Icons.people_outline, Icons.people, 'Clientes'),
        (Icons.search, Icons.manage_search, 'Consultar'),
        (Icons.lock_outlined, Icons.lock, 'Cofre'),
        // Um servidor até a 1.1.1.2 não tem (App.pagamentosDisponiveis).
        if (App.pagamentosDisponiveis)
          (Icons.payments_outlined, Icons.payments, 'Pagamentos'),
      ];
      // Sem prestador ativo (instalação nova, ou o último foi excluído) não há o que emitir,
      // cadastrar, consultar nem sincronizar: os quatro destinos ficam apagados e só as
      // Configurações continuam disponíveis, inclusive Avançado › Backup.
      final semAtivo = app.prestador.isEmpty;
      final parado = travado(context) || semAtivo;
      // Tema ESCOPADO do trilho: primary translúcido vira a cor de hover dos destinos.
      final trilho = Theme(
        data: temaTrilho(),
        child: Builder(
          builder: (context) => LayoutBuilder(
            builder: (context, _) => NavigationRail(
              labelType: NavigationRailLabelType.all,
              extended: false,
              minWidth: 92,
              groupAlignment: _alinhamentoGrupo,
              backgroundColor: Colors.transparent,
              leadingAtTop: true,
              trailing: _rodape(context),
              trailingAtBottom: true,
              scrollable: false,
              selectedIndex: semAtivo ? null : App.navTrilho[app.navAtual],
              onDestinationSelected: parado
                  ? null
                  : (i) {
                      // O destino é do Material: sem isto, o clique no ícone (fora do
                      // rótulo) entrava na trilha como "área sem texto".
                      Trilha.acao(context, 'clique em "${destinos[i].$3}"');
                      app.irPara(App.trilhoNav[i]);
                    },
              destinations: [
                for (final (icone, iconeSel, rotulo) in destinos)
                  NavigationRailDestination(
                    disabled: parado,
                    icon: rotulo == 'Emitir em Lote' && app.lotesPendentes > 0
                        ? Badge(
                            label: const Tx('1', idLayout: 'Texto.casca.1'),
                            backgroundColor: Colors.orange,
                            child: Icon(icone, color: Colors.orange),
                          )
                        : Icon(icone),
                    selectedIcon:
                        rotulo == 'Emitir em Lote' && app.lotesPendentes > 0
                        ? Badge(
                            label: const Tx('1', idLayout: 'Texto.casca.1_'),
                            backgroundColor: Colors.orange,
                            child: Icon(iconeSel, color: Colors.orange),
                          )
                        : Icon(iconeSel),
                    label: Tx(rotulo, tema: (_) => rotulo == 'Emitir em Lote' && app.lotesPendentes > 0
                          ? const TextStyle(color: Colors.orange)
                          : null, idLayout: 'Texto.casca.texto524'),
                  ),
              ],
            ),
          ),
        ),
      );
      // MÃOZINHA só sobre os botões: uma camada do tamanho exato do grupo de destinos,
      // posicionada pela mesma conta do trilho, que possui o cursor e deixa os cliques e
      // o hover atravessarem.
      final pilha = Stack(
        clipBehavior: Clip.hardEdge,
        children: [
          Container(child: trilho),
          Positioned.fill(
            child: PonteiroTransparente(
              child: col(
                [
                  const Ct(altura: _topo),
                  Expanded(
                    child: Ct(
                      alinhar: const Alignment(0, _alinhamentoGrupo),
                      child: Gesto(
                        cursor: semAtivo
                            ? SystemMouseCursors.basic
                            : SystemMouseCursors.click,
                        child: Ct(altura: destinos.length * _destinoH),
                      ),
                    ),
                  ),
                  // O rodapé: Configurações e Ajuda.
                  const Ct(altura: _destinoH * 2),
                ],
                espaco: 0,
                idLayout: 'Grupo.casca.col.5',
              ),
            ),
          ),
        ],
      );
      // Janela baixa (900×640 com um aviso no topo): com os sete destinos e o rodapé, o
      // trilho não cabe; ele rola, na altura natural, em vez de cortar Configurações e Ajuda.
      final alturaNatural = _topo + destinos.length * _destinoH + _destinoH * 2;
      return LayoutBuilder(
        builder: (context, limites) => limites.maxHeight >= alturaNatural
            ? pilha
            : SingleChildScrollView(
                child: SizedBox(height: alturaNatural, child: pilha),
              ),
      );
    },
  );
}

// --------------------------------------------------------------------------- //
// Janelas e avisos
// --------------------------------------------------------------------------- //
class _CamadaDialogos extends StatelessWidget {
  const _CamadaDialogos({required this.app});
  final App app;

  static const _alturaEstimadaAncorado = 470.0;

  Widget _entrada(BuildContext context, Dialogo d, bool topo) {
    Widget corpo;
    final ancora = d.ancora;
    if (ancora == null) {
      // Véu MODAL: absorve o clique fora do cartão, com a seta normal do mouse.
      corpo = Gesto(
        cursor: SystemMouseCursors.basic,
        aoTocar: () {},
        trilha: '',
        child: Ct(
          cor: Colors.black.withValues(alpha: 0.45),
          alinhar: Alignment.center,
          child: CartaoDialogo(d),
        ),
      );
    } else {
      // Janela ancorada (transitória): abre logo abaixo do ponto clicado, véu leve, e o
      // clique fora FECHA — comportamento de menu.
      final tamanho = MediaQuery.sizeOf(context);
      final largura = d.larguraFixa + 48;
      final x = (ancora.dx - 24).clamp(
        8.0,
        (tamanho.width - largura - 8).clamp(8.0, double.infinity),
      );
      final y = (ancora.dy + 18).clamp(
        8.0,
        (tamanho.height - _alturaEstimadaAncorado).clamp(8.0, double.infinity),
      );
      corpo = Stack(
        clipBehavior: Clip.hardEdge,
        children: [
          Positioned.fill(
            child: Gesto(
              cursor: SystemMouseCursors.basic,
              aoTocar: app.fecharDialogo,
              trilha: 'fora da janela (fecha a janela)',
              child: Ct(cor: Colors.black.withValues(alpha: 0.10)),
            ),
          ),
          Positioned(left: x, top: y, child: CartaoDialogo(d)),
        ],
      );
    }
    // Foco preso na janela do TOPO: as de baixo ficam inertes.
    return Positioned.fill(
      key: ObjectKey(d),
      child: ExcludeFocus(
        excluding: !topo,
        child: Travar(
          se: !topo,
          child: FocusScope(autofocus: true, child: Container(child: corpo)),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int>(
    valueListenable: app.tiqueDialogos,
    builder: (context, _, _) {
      if (app.dialogos.isEmpty) return const SizedBox.shrink();
      return Stack(
        clipBehavior: Clip.hardEdge,
        children: [
          for (final d in app.dialogos)
            _entrada(context, d, d == app.dialogos.last),
        ],
      );
    },
  );
}

class _Avisos extends StatelessWidget {
  const _Avisos({required this.app});
  final App app;

  Widget _barra(Aviso a) => Gesto(
    key: ObjectKey(a),
    cursor: SystemMouseCursors.click,
    // Clicar no aviso fecha na hora; o registro continua no histórico.
    aoTocar: () => app.expirarAviso(a),
    child: Ct(
      cor: a.erro
          ? Colors.red.shade700
          : a.aviso
          ? corAviso
          : Colors.grey.shade900,
      raio: BorderRadius.circular(8),
      padding: const EdgeInsets.fromLTRB(18, 14, 18, 14),
      child: lin([
        if (a.progresso)
          anel(tamanho: 16, traco: 2, cor: Colors.white)
        else if (a.feito && !a.erro)
          const Icon(Icons.check_circle_outline, color: Colors.white, size: 18)
        else if (a.erro)
          const Icon(Icons.error_outline, color: Colors.white, size: 18)
        else if (a.aviso)
          const Icon(Icons.info_outline, color: Colors.white, size: 18),
        Expanded(
          child: Tx(
            a.msg,
            cor: Colors.white,
            largura: TamanhosNavegacao.rotuloAMsg.largura,
            altura: TamanhosNavegacao.rotuloAMsg.altura,
            idLayout: 'TamanhosNavegacao.rotuloAMsg',
          ),
        ),
      ], idLayout: 'Grupo.casca.lin.4'),
    ),
  );

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int>(
    valueListenable: app.tiqueAvisos,
    builder: (context, _, _) => col(
      [for (final a in app.avisos) _barra(a)],
      espaco: 6,
      justa: true,
      idLayout: 'Grupo.casca.col.6',
    ),
  );
}
