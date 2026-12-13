// Atualização do programa: a procura sozinha ao entrar (no máximo uma vez por dia), o botão
// "Atualização disponível" no topo e a janela que baixa, confere e instala a versão nova.
// O núcleo consulta a release, baixa o pacote e aciona o atualizador. Quando a versão pede o
// instalador (ou falta concluir uma atualização feita pelo botão), o núcleo baixa o instalador
// e o abre com permissão de administrador; o programa fecha para ele trocar os arquivos.
import 'dart:async';

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/material.dart';

import '../kit/flet.dart';
import 'app.dart';
import 'sistema.dart';

/// A versão nova encontrada (null = nenhuma): o botão do topo aparece enquanto houver.
final atualizacaoDisponivel = ValueNotifier<Map<String, dynamic>?>(null);
final _avisoExibido = Expando<String>();

const _verde = Color(0xFF15803D);

/// Procura versão nova. [automatica]: a procura sozinha ao entrar (respeita o intervalo, a
/// opção desligada e a versão pulada, e nunca mostra erro). Manual: sempre consulta e diz o
/// resultado.
Future<void> procurarAtualizacao(
  App app, {
  bool automatica = false,
  bool aoEntrar = false,
}) async {
  // No navegador não há programa para atualizar: a página vem do servidor e muda com ele.
  if (kIsWeb) return;
  if (automatica) {
    if (!app.temPermissao('config.atualizacao.preparar', somenteLogado: true))
      return;
  } else if (!await app.autorizarAcao('config.atualizacao.preparar')) {
    return;
  }
  final h = automatica ? null : app.toastProgresso('Procurando versão nova…');
  try {
    final r = Map<String, dynamic>.from(
      await chamar<Map>('atualizacao.verificar', {
        'automatica': automatica,
        'ao_entrar': aoEntrar,
      }),
    );
    if (!app.viva) return;
    if (r['disponivel'] == true) {
      if (h != null) {
        app.toastFim(h, 'Versão ${r['versao']} disponível.');
      }
      mostrarAtualizacaoDisponivel(app, r, automatica: automatica);
    } else if (h != null && r['aviso'] != null) {
      app.toastFim(h, '${r['aviso']}', aviso: true);
    } else if (h != null) {
      app.toastFim(
        h,
        'Você já está na versão mais recente (${r['versao_atual']}).',
      );
    }
  } catch (e) {
    if (h != null) app.toastFim(h, '$e', erro: true);
  }
}

final _concluirOferecido = Expando<bool>();

/// Instalação atualizada pelo botão a partir de uma versão anterior (ou sem o serviço de
/// dados): falta rodar o instalador desta versão uma vez. Quem pode instalar atualizações vê o
/// convite uma vez por sessão; ele fica também em Configurações › Avançado › Atualizações.
void oferecerConcluirAtualizacao(App app) {
  // No navegador não há instalação para concluir.
  if (kIsWeb || !app.viva || _concluirOferecido[app] == true) return;
  if (!app.temPermissao('config.atualizacao.instalar', somenteLogado: true)) {
    return;
  }
  final Map<String, dynamic> estado;
  try {
    estado = jaMapa('atualizacao.estado');
  } catch (_) {
    return;
  }
  if (estado['instalacao_incompleta'] != true) return;
  // Uma versão nova que já pede o instalador conclui tudo de uma vez.
  if (atualizacaoDisponivel.value?['exige_instalador'] == true) return;
  if (app.ocupado || app.dialogos.isNotEmpty) {
    app.agendar(
      const Duration(seconds: 2),
      () => oferecerConcluirAtualizacao(app),
    );
    return;
  }
  _concluirOferecido[app] = true;
  registrar(
    'Instalação sem o instalador desta versão (atualizada pelo botão): convite para concluir '
    'a atualização mostrado.',
    nivel: 'warning',
  );
  concluirAtualizacao(app, estado);
}

/// A janela "Concluir a atualização": roda o instalador desta versão.
void concluirAtualizacao(App app, [Map<String, dynamic>? estado]) {
  if (app.dialogos.any((d) => d.marcador == 'concluir_atualizacao')) return;
  final String versao;
  try {
    versao = '${(estado ?? jaMapa('atualizacao.estado'))['versao'] ?? ''}';
  } catch (e) {
    app.toast('$e', erro: true);
    return;
  }
  late final Dialogo d;
  d = Dialogo(
    largura: 560,
    marcador: 'concluir_atualizacao',
    titulo: (_) => app.tituloComX('Concluir a atualização'),
    conteudo: (_) => Tx(
      'O Baiacu foi atualizado para a versão $versao pelo botão. Para terminar, falta rodar o '
      'instalador desta versão uma vez: ele atualiza o atualizador e o serviço de dados e '
      'ajusta as permissões das pastas. O Windows vai pedir a permissão de um administrador. '
      'Seus dados não são alterados, e no fim o instalador oferece abrir o Baiacu de novo.',
      tema: (_) => const TextStyle(fontSize: Letra.texto),
      idLayout: 'Texto.atualizacao.concluir',
    ),
    acoes: (_) => [
      Botao.contorno(
        'Depois',
        aoClicar: () => app.fecharEsta(d),
        idLayout: 'Atualizacao.botaoConcluirDepois',
      ),
      Botao(
        'Concluir agora',
        icone: Icons.admin_panel_settings,
        fundo: _verde,
        cor: Colors.white,
        aoClicar: () {
          app.fecharEsta(d);
          unawaited(_peloInstalador(app, versao));
        },
        idLayout: 'Atualizacao.botaoConcluirAgora',
      ),
    ],
    alinhamentoAcoes: MainAxisAlignment.end,
    idLayout: 'Janela.atualizacao.concluir',
  );
  app.mostrarDialogo(d);
}

void mostrarAtualizacaoDisponivel(
  App app,
  Map<String, dynamic> info, {
  required bool automatica,
}) {
  atualizacaoDisponivel.value = info;
  if (!automatica) {
    abrirAtualizacao(app);
    return;
  }

  final versao = '${info['versao']}';
  void avisar() {
    if (!app.viva ||
        _avisoExibido[app] == versao ||
        atualizacaoDisponivel.value?['versao'] != info['versao'] ||
        !app.temPermissao('config.atualizacao', somenteLogado: true)) {
      return;
    }
    if (app.ocupado || app.dialogos.isNotEmpty) {
      app.agendar(const Duration(seconds: 2), avisar);
      return;
    }
    abrirAtualizacao(app);
  }

  avisar();
}

/// O botão do topo. Só aparece com versão nova.
class BotaoAtualizacao extends StatelessWidget {
  const BotaoAtualizacao({super.key, required this.app});
  final App app;

  @override
  Widget build(BuildContext context) =>
      ValueListenableBuilder<Map<String, dynamic>?>(
        valueListenable: atualizacaoDisponivel,
        builder: (context, info, _) {
          if (info == null) return const SizedBox.shrink();
          return Padding(
            padding: const EdgeInsets.symmetric(horizontal: 6),
            child: Tooltip(
              message: 'Clique para abrir as opções de atualização.',
              child: InkWell(
                mouseCursor: SystemMouseCursors.click,
                borderRadius: BorderRadius.circular(20),
                onTap: () => abrirAtualizacao(app),
                child: Container(
                  padding: const EdgeInsets.fromLTRB(10, 5, 12, 5),
                  decoration: BoxDecoration(
                    color: _verde.withValues(alpha: 0.10),
                    borderRadius: BorderRadius.circular(20),
                    border: Border.all(color: _verde.withValues(alpha: 0.45)),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Icon(
                        Icons.system_update_alt,
                        size: 16,
                        color: _verde,
                      ),
                      const SizedBox(width: 6),
                      Tx('Atualização disponível', tema: (_) => const TextStyle(
                          fontSize: Letra.texto,
                          fontWeight: FontWeight.w600,
                          color: _verde,
                        ), idLayout: 'Texto.atualizacao.atualizacaoDisponivel'),
                    ],
                  ),
                ),
              ),
            ),
          );
        },
      );
}

/// A janela da versão nova com acesso à página da release e opções de atualização.
void abrirAtualizacao(App app) {
  final info = atualizacaoDisponivel.value;
  if (info == null) return;
  if (!app.temPermissao('config.atualizacao')) {
    app.exigirPermissao('config.atualizacao', () => abrirAtualizacao(app));
    return;
  }
  final versao = '${info['versao'] ?? ''}';
  if (app.dialogos.any((d) => d.marcador == 'atualizacao_disponivel')) return;
  _avisoExibido[app] = versao;
  final pagina = '${info['pagina'] ?? ''}'.trim();
  final instalavel = info['instalavel'] == true;
  // Esta instalação só recebe a versão pelo instalador, com permissão de administrador.
  final peloInstalador = instalavel && info['exige_instalador'] == true;
  final mb = ((info['tamanho'] as num?) ?? 0) / 1048576;
  var pulando = false;
  void abrirPagina() {
    try {
      abrirEndereco(pagina);
    } catch (e) {
      app.toast('$e', erro: true);
    }
  }

  late final Dialogo d;
  d = Dialogo(
    largura: 620,
    marcador: 'atualizacao_disponivel',
    titulo: (_) => LinhaTitulo([
      Expanded(child: textoTitulo('Versão $versao disponível')),
      BotaoIcone(
        Icons.close,
        dica: 'Fechar (Esc)',
        aoClicar: () => app.fecharEsta(d),
        largura: TamanhosDialogos.botaoFecharEsc.largura,
        altura: TamanhosDialogos.botaoFecharEsc.altura,
        idLayout: TamanhosDialogos.botaoFecharEsc.id,
      ),
    ]),
    conteudo: (context) {
      final esquema = Theme.of(context).colorScheme;
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Tx('Você usa a versão ${info['versao_atual']}. A atualização mantém todos os seus '
            'dados (cadastros, notas, certificados e configurações).'
            '${mb > 0 ? ' Download de ${mb.toStringAsFixed(0)} MB.' : ''}', tema: (_) => const TextStyle(fontSize: Letra.texto), idLayout: 'Texto.atualizacao.texto202'),
          if (peloInstalador) ...[
            const SizedBox(height: 10),
            Tx(
              'Esta versão é instalada pelo instalador do Baiacu: o Windows vai pedir a '
              'permissão de um administrador. O instalador atualiza também o atualizador e o '
              'serviço de dados, e no fim oferece abrir o Baiacu de novo.',
              tema: (_) => const TextStyle(fontSize: Letra.texto),
              idLayout: 'Texto.atualizacao.peloInstalador',
            ),
          ],
          if (instalavel && pagina.isNotEmpty) ...[
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: Botao.texto(
                'Ver notas da versão no GitHub',
                icone: Icons.open_in_new,
                aoClicar: abrirPagina,
                largura: TamanhosDialogos.linkNotasAtualizacao.largura,
                altura: TamanhosDialogos.linkNotasAtualizacao.altura,
                idLayout: TamanhosDialogos.linkNotasAtualizacao.id,
              ),
            ),
          ],
          if (!instalavel) ...[
            const SizedBox(height: 10),
            Tx('Esta cópia do programa não pode se atualizar sozinha (modo de desenvolvimento). '
              'Baixe a versão nova pela página do projeto.', tema: (_) => TextStyle(
                fontSize: Letra.apoio,
                color: esquema.onSurfaceVariant,
              ), idLayout: 'Texto.atualizacao.texto224'),
          ],
        ],
      );
    },
    acoes: (context) => [
      Botao.texto(
        'Pular esta versão',
        aoClicar: pulando
            ? null
            : () async {
                if (pulando) return;
                pulando = true;
                d.atualizar();
                try {
                  await chamar<Object?>('atualizacao.configurar', {
                    'pular': versao,
                  });
                } catch (e) {
                  pulando = false;
                  if (app.viva) {
                    if (d.aberto) d.atualizar();
                    app.toast(
                      'Não foi possível pular esta versão. $e',
                      erro: true,
                    );
                  }
                  return;
                }
                if (atualizacaoDisponivel.value?['versao'] == info['versao']) {
                  atualizacaoDisponivel.value = null;
                }
                if (!app.viva) return;
                app.fecharEsta(d);
                app.toast(
                  'A versão $versao não será mais oferecida. Você pode procurar de novo em '
                  'Configurações › Geral › Atualizações.',
                );
              },
        idLayout: 'Atualizacao.botaoPular',
      ),
      Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Botao.contorno(
            'Depois',
            aoClicar: () => app.fecharEsta(d),
            idLayout: 'Atualizacao.botaoDepois',
          ),
          const SizedBox(width: 8),
          if (peloInstalador)
            Botao(
              'Atualizar (administrador)',
              icone: Icons.admin_panel_settings,
              fundo: _verde,
              cor: Colors.white,
              aoClicar: () {
                app.fecharEsta(d);
                unawaited(_peloInstalador(app, versao));
              },
              idLayout: 'Atualizacao.botaoAtualizarAdministrador',
            )
          else if (instalavel)
            Botao(
              'Atualizar agora',
              icone: Icons.download,
              fundo: _verde,
              cor: Colors.white,
              aoClicar: () {
                app.fecharEsta(d);
                _baixarEInstalar(app, versao);
              },
              idLayout: 'Atualizacao.botaoAtualizarAgora',
            )
          else
            Botao(
              'Ver versão no GitHub',
              icone: Icons.open_in_new,
              aoClicar: pagina.isEmpty ? null : abrirPagina,
              idLayout: 'Atualizacao.botaoPaginaDownload',
            ),
        ],
      ),
    ],
    alinhamentoAcoes: MainAxisAlignment.spaceBetween,
    idLayout: 'Janela.atualizacao',
  );
  app.mostrarDialogo(d);
}

bool _baixando = false;

/// A janela com a etapa e a barra de andamento de um download.
({Dialogo janela, ValueNotifier<Map<String, Object?>> andamento})
_janelaDeAndamento(String titulo) {
  final andamento = ValueNotifier<Map<String, Object?>>({
    'etapa': 'Preparando o download…',
    'percentual': null,
  });
  final janela = Dialogo(
    largura: 480,
    titulo: (_) => LinhaTitulo([textoTitulo(titulo)]),
    conteudo: (_) => ValueListenableBuilder<Map<String, Object?>>(
      valueListenable: andamento,
      builder: (context, estado, _) {
        final percentual = estado['percentual'] as num?;
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Tx('${estado['etapa']}', tema: (_) => const TextStyle(fontSize: Letra.texto), idLayout: 'Texto.atualizacao.texto337'),
            const SizedBox(height: 16),
            LinearProgressIndicator(
              value: percentual == null
                  ? null
                  : (percentual / 100).clamp(0.0, 1.0),
            ),
            const SizedBox(height: 8),
            if (percentual != null)
              Tx('${percentual.round()}%', alinhar: TextAlign.right, idLayout: 'Texto.atualizacao.texto349'),
          ],
        );
      },
    ), idLayout: 'Janela.atualizacao.download',
  );
  return (janela: janela, andamento: andamento);
}

/// Caminho completo: o núcleo baixa o instalador da versão, confere a impressão digital e o
/// abre com permissão de administrador (o Windows pergunta). Aberto o instalador, o programa
/// fecha para ele trocar os arquivos. [versao] igual à atual conclui a atualização feita
/// pelo botão.
Future<void> _peloInstalador(App app, String versao) async {
  if (_baixando) return;
  if (app.ocupado) {
    app.toast(
      'Conclua a operação em andamento antes de instalar a atualização.',
      erro: true,
    );
    return;
  }
  if (!await app.autorizarAcao('config.atualizacao.instalar')) return;
  if (_baixando || !app.viva) return;
  _baixando = true;
  final h = app.toastProgresso('Baixando o instalador da versão $versao…');
  final (:janela, :andamento) = _janelaDeAndamento('Baixando o instalador');
  app.mostrarDialogo(janela);
  app.emSegundoPlano(() async {
    try {
      await Nucleo.chamarAcompanhando<Map>(
        'atualizacao.pelo_instalador',
        {'versao': versao},
        aoAvisar: (aviso) {
          if (aviso is Map && aviso['etapa'] != null) {
            andamento.value = {
              'etapa': '${aviso['etapa']}',
              'percentual': aviso['percentual'],
            };
            app.toastAndamento(h, '${aviso['etapa']}…');
          }
        },
      );
      app.toastFim(h, 'Instalador aberto. O Baiacu fecha para ele trocar os arquivos.');
      registrar('Instalador da versão $versao aberto: fechando para instalar.');
      // Fora do trabalho em segundo plano: fechar o programa espera ele terminar.
      app.agendar(
        const Duration(milliseconds: 100),
        () => unawaited(app.fechar()),
      );
    } catch (e) {
      app.toastFim(h, '$e', erro: true);
    } finally {
      app.fecharEsta(janela);
      andamento.dispose();
      _baixando = false;
    }
  });
}

void _baixarEInstalar(App app, String versao) {
  if (!app.temPermissao('config.atualizacao.preparar')) {
    app.exigirPermissao(
      'config.atualizacao.preparar',
      () => _baixarEInstalar(app, versao),
    );
    return;
  }
  if (_baixando) return;
  _baixando = true;
  final h = app.toastProgresso('Baixando a versão $versao…');
  final (:janela, :andamento) = _janelaDeAndamento('Baixando a atualização');
  app.mostrarDialogo(janela);
  app.emSegundoPlano(() async {
    try {
      final baixada = await Nucleo.chamarAcompanhando<Map>(
        'atualizacao.baixar',
        {'versao': versao},
        aoAvisar: (aviso) {
          if (aviso is Map && aviso['etapa'] != null) {
            andamento.value = {
              'etapa': '${aviso['etapa']}',
              'percentual': aviso['percentual'],
            };
            app.toastAndamento(h, '${aviso['etapa']}…');
          }
        },
      );
      final versaoBaixada = '${baixada['versao']}';
      app.fecharEsta(janela);
      app.toastFim(h, 'Versão $versaoBaixada baixada e conferida.');
      // Fora do trabalho em segundo plano: fechar o programa espera ele terminar.
      app.agendar(
        const Duration(milliseconds: 100),
        () => _confirmar(app, versaoBaixada),
      );
    } catch (e) {
      app.toastFim(h, 'Não foi possível atualizar: $e', erro: true);
    } finally {
      app.fecharEsta(janela);
      andamento.dispose();
      _baixando = false;
    }
  });
}

void _confirmar(App app, String versao) {
  var instalando = false;
  late final Dialogo d;
  d = Dialogo(
    largura: 480,
    titulo: (_) => app.tituloComX('Instalar a versão $versao'),
    conteudo: (_) => Tx('O programa vai fechar, instalar a versão nova e abrir de novo sozinho em alguns '
      'segundos. Seus dados não são alterados.', tema: (_) => TextStyle(fontSize: Letra.texto), idLayout: 'Texto.atualizacao.texto395'),
    acoes: (_) => [
      Botao.contorno(
        'Instalar depois',
        aoClicar: () => app.fecharEsta(d),
        idLayout: 'Atualizacao.botaoInstalarDepois',
      ),
      Botao(
        'Instalar e reiniciar',
        icone: Icons.restart_alt,
        fundo: _verde,
        cor: Colors.white,
        idLayout: 'Atualizacao.botaoInstalarReiniciar',
        aoClicar: () async {
          if (app.ocupado) {
            app.toast(
              'Conclua a operação em andamento antes de instalar a atualização.',
              erro: true,
            );
            return;
          }
          if (instalando ||
              !await app.autorizarAcao('config.atualizacao.instalar'))
            return;
          if (instalando || !d.aberto) return;
          instalando = true;
          final progresso = app.toastProgresso('Preparando a instalação…');
          try {
            await chamar<Object?>('atualizacao.instalar', {'versao': versao});
            app.toastFim(progresso, 'Atualizador iniciado.');
          } catch (e) {
            instalando = false;
            app.toastFim(progresso, '$e', erro: true);
            return;
          }
          app.fecharEsta(d);
          registrar(
            'Atualização para a versão $versao: fechando para instalar.',
          );
          await app.fechar();
        },
      ),
    ],
    alinhamentoAcoes: MainAxisAlignment.end,
    idLayout: 'Janela.atualizacao.confirmar',
  );
  app.mostrarDialogo(d);
}
