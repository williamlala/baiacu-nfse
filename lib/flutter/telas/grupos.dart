/// Grupos de clientes: a janela de gerenciamento (aberta pela tela de Clientes) e as
/// pequenas janelas de adicionar, renomear e remover.
library;

import 'dart:async';

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';

const grupoMax = 20; // comprimento máximo do nome de um grupo

/// Na hora no modo normal; no Modo Cliente, um Future (a lista vem do servidor).
FutureOr<List<String>> _listarGrupos(String prestador) => emSeguida(
  agora<List>('cadastro.list_grupos', {'prestador': prestador}),
  (List l) => l.cast<String>(),
);

/// A LISTA ocupa a janela inteira; no rodapé ficam "Adicionar grupo" (esquerda) e "Editar"
/// (direita). Fora do modo de edição tudo fica apagado — só o "Editar" (senha nível 2)
/// destrava; ele some depois de liberar.
Future<void> abrirGrupos(App app) async {
  if (!app.temPermissao('clientes.grupos')) {
    app.exigirPermissao('clientes.grupos', () => abrirGrupos(app));
    return;
  }
  if (app.prestador.isEmpty) {
    app.toast('Selecione um prestador.', erro: true);
    return;
  }
  final p = app.prestador;
  // A lista é lida ao abrir e depois de cada mudança (no Modo Cliente, no servidor), nunca
  // durante o desenho da janela.
  final lido = await app.lerParaAbrir(
    'os grupos de clientes',
    () => _listarGrupos(p),
  );
  if (lido == null || app.prestador != p) return;
  var grupos = lido.$1;
  late final Dialogo d;
  var editavel = false;
  var leitura = 0;

  Future<void> reler() async {
    final n = ++leitura;
    try {
      final lista = await _listarGrupos(p);
      if (n != leitura || !d.aberto) return;
      grupos = lista;
    } catch (e) {
      if (n == leitura && d.aberto) {
        app.toast('Não foi possível atualizar a lista de grupos: $e', erro: true);
      }
    }
    if (d.aberto) d.atualizar();
  }

  void refazer() {
    app.gruposMudaram();
    unawaited(reler());
  }

  List<Widget> linhas() {
    final cor = editavel
        ? null
        : Colors.grey.shade500; // fora do modo Editar: apagado
    return [
      for (final g in grupos)
        Ct(
          // respiro à direita: os botões não ficam por baixo da barra de rolagem
          padding: const EdgeInsets.fromLTRB(0, 0, 14, 0),
          child: lin([
            Expanded(
              child: Tx(
                g,
                cor: cor,
                largura: TamanhosGrupos.rotuloG.largura,
                altura: TamanhosGrupos.rotuloG.altura,
                idLayout: 'TamanhosGrupos.rotuloG',
              ),
            ),
            BotaoIcone(
              Icones.editar,
              dica: 'Renomear',
              desabilitado: !editavel,
              cursorTravado: true,
              aoClicar: () => _renomear(app, p, g, refazer),
              largura: TamanhosGrupos.botaoRenomear.largura,
              altura: TamanhosGrupos.botaoRenomear.altura,
              idLayout: 'TamanhosGrupos.botaoRenomear',
            ),
            BotaoIcone(
              Icones.excluir,
              cor: Colors.red.shade400,
              dica: 'Remover',
              desabilitado: !editavel,
              cursorTravado: true,
              aoClicar: () => _remover(app, p, g, refazer),
              largura: TamanhosGrupos.botaoRemover2.largura,
              altura: TamanhosGrupos.botaoRemover2.altura,
              idLayout: 'TamanhosGrupos.botaoRemover2',
            ),
          ], idLayout: 'Grupo.grupos.lin.1'),
        ),
      if (grupos.isEmpty)
        Tx(
          'Nenhum grupo cadastrado.',
          italico: true,
          cor: Colors.grey.shade600,
          largura: TamanhosGrupos.rotuloNenhumGrupoCadastrado.largura,
          altura: TamanhosGrupos.rotuloNenhumGrupoCadastrado.altura,
          idLayout: 'TamanhosGrupos.rotuloNenhumGrupoCadastrado',
        ),
    ];
  }

  d = Dialogo(
    titulo: (_) => app.tituloComX('Grupos de clientes'),
    largura: 520,
    alinhamentoAcoes: MainAxisAlignment.spaceBetween,
    conteudo: (_) => SizedBox(
      height: 460,
      child: col([
        Tx(
          'Para renomear ou remover grupos, clique em Editar.',
          tam: Letra.apoio,
          cor: Colors.grey.shade700,
          largura: TamanhosGrupos
              .rotuloParaAdicionarRenomearOuRemoverGruposCliqueEm
              .largura,
          altura: TamanhosGrupos
              .rotuloParaAdicionarRenomearOuRemoverGruposCliqueEm
              .altura,
          idLayout: 'TamanhosGrupos.rotuloParaAdicionarRenomearOuRemoverGruposCliqueEm',
        ),
        // Lista EXPANDIDA com rolagem própria; a caixa fica SEM respiro à direita para a
        // barra de rolagem encostar no canto.
        Expanded(
          child: Ct(
            key: const ValueKey('Grupos.lista'),
            largura: double.infinity,
            borda: Border.all(color: Colors.grey.shade300, width: 1),
            raio: BorderRadius.circular(8),
            padding: const EdgeInsets.fromLTRB(12, 8, 0, 8),
            child: col(
              linhas(),
              espaco: 4,
              rolar: true,
              idLayout: 'Grupo.grupos.col.2',
            ),
          ),
        ),
      ], idLayout: 'Grupo.grupos.col.1'),
    ),
    acoes: (_) => [
      Botao(
        'Adicionar grupo',
        icone: Icones.incluir,
        aoClicar: () => _adicionar(app, p, refazer),
        largura: TamanhosGrupos.botaoAdicionarGrupo.largura,
        altura: TamanhosGrupos.botaoAdicionarGrupo.altura,
        idLayout: 'TamanhosGrupos.botaoAdicionarGrupo',
      ),
      if (!editavel && grupos.isNotEmpty)
        Botao.contorno(
          'Editar',
          icone: Icones.editar,
          aoClicar: () => app.exigirPermissao('clientes.grupos', () {
            editavel = true;
            d.atualizar();
          }),
          largura: TamanhosGrupos.botaoEditar.largura,
          altura: TamanhosGrupos.botaoEditar.altura,
          idLayout: 'TamanhosGrupos.botaoEditar',
        ),
    ],
    idLayout: 'Janela.grupos.Dialogo.1',
  );
  // Esc com a edição liberada: a lista volta a travar (aqui nada fica por salvar). O Esc
  // seguinte fecha.
  d.escCancelaEdicao = () {
    if (!editavel) return false;
    editavel = false;
    d.atualizar();
    return true;
  };
  app.mostrarDialogo(d);
}

/// Só o nome e pronto (Enter também salva).
void _adicionar(App app, String prestador, VoidCallback refazer) {
  late final Dialogo d;
  late final TextEditingController nome;
  var gravando = false;

  Future<void> salvar() async {
    if (gravando) return;
    if (nome.text.trim().isEmpty) {
      app.toast('Informe o nome do grupo.', erro: true);
      return;
    }
    gravando = true;
    try {
      await agora<Object?>('cadastro.add_grupo', {
        'prestador': prestador,
        'nome': nome.text,
      });
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    } finally {
      gravando = false;
    }
    app.fecharEsta(d);
    refazer();
    app.toast('Grupo adicionado.');
  }

  d = Dialogo(
    titulo: (_) => textoTitulo('Adicionar grupo'),
    largura: 360,
    conteudo: (_) => col(
      [
        CampoTexto(
          controle: nome,
          rotulo: 'Nome do grupo',
          largura: TamanhosGrupos.campoNomeDoGrupo.largura,
          maximo: grupoMax,
          focoInicial: true,
          aoEnviar: (_) => salvar(),
          altura: TamanhosGrupos.campoNomeDoGrupo.altura,
          idLayout: 'TamanhosGrupos.campoNomeDoGrupo',
        ),
      ],
      justa: true,
      idLayout: 'Grupo.grupos.col.3',
    ),
    acoes: (_) => [
      Botao.texto(
        'Cancelar',
        aoClicar: app.fecharDialogo,
        largura: TamanhosGrupos.botaoCancelar.largura,
        altura: TamanhosGrupos.botaoCancelar.altura,
        idLayout: 'TamanhosGrupos.botaoCancelar',
      ),
      Botao(
        'Adicionar',
        icone: Icones.incluir,
        aoClicar: salvar,
        largura: TamanhosGrupos.botaoAdicionar.largura,
        altura: TamanhosGrupos.botaoAdicionar.altura,
        idLayout: 'TamanhosGrupos.botaoAdicionar',
      ),
    ],
    idLayout: 'Janela.grupos.Dialogo.2',
  );
  nome = d.texto();
  app.mostrarDialogo(d);
}

void _renomear(App app, String prestador, String atual, VoidCallback refazer) {
  late final Dialogo d;
  late final TextEditingController nome;
  var gravando = false;
  d = Dialogo(
    titulo: (_) => textoTitulo('Renomear grupo'),
    conteudo: (_) => CampoTexto(
      controle: nome,
      rotulo: 'Novo nome',
      largura: TamanhosGrupos.campoNovoNome.largura,
      maximo: grupoMax,
      altura: TamanhosGrupos.campoNovoNome.altura,
      idLayout: 'TamanhosGrupos.campoNovoNome',
    ),
    acoes: (_) => [
      Botao.texto(
        'Cancelar',
        aoClicar: app.fecharDialogo,
        largura: TamanhosGrupos.botaoCancelar2.largura,
        altura: TamanhosGrupos.botaoCancelar2.altura,
        idLayout: 'TamanhosGrupos.botaoCancelar2',
      ),
      Botao(
        'Salvar',
        aoClicar: () async {
          if (gravando) return;
          gravando = true;
          try {
            await agora<Object?>('cadastro.rename_grupo', {
              'prestador': prestador,
              'antigo': atual,
              'novo': nome.text,
            });
          } catch (e) {
            app.toast('$e', erro: true);
            return;
          } finally {
            gravando = false;
          }
          app.fecharEsta(d);
          refazer();
        },
        largura: TamanhosGrupos.botaoSalvar.largura,
        altura: TamanhosGrupos.botaoSalvar.altura,
        idLayout: 'TamanhosGrupos.botaoSalvar',
      ),
    ],
    idLayout: 'Janela.grupos.Dialogo.3',
  );
  nome = d.texto(atual);
  app.mostrarDialogo(d);
}

void _remover(App app, String prestador, String nome, VoidCallback refazer) {
  late final Dialogo d;
  var removendo = false;
  app.mostrarDialogo(
    d = Dialogo(
      titulo: (_) => textoTitulo('Remover grupo'),
      conteudo: (_) => Tx(
        'Remover o grupo "$nome"? Os clientes desse grupo ficarão sem grupo.',
        largura:
            TamanhosGrupos.rotuloRemoverOGrupoNomeOsClientesDesseGrupo.largura,
        altura:
            TamanhosGrupos.rotuloRemoverOGrupoNomeOsClientesDesseGrupo.altura,
        idLayout: 'TamanhosGrupos.rotuloRemoverOGrupoNomeOsClientesDesseGrupo',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: app.fecharDialogo,
          largura: TamanhosGrupos.botaoCancelar3.largura,
          altura: TamanhosGrupos.botaoCancelar3.altura,
          idLayout: 'TamanhosGrupos.botaoCancelar3',
        ),
        Botao(
          'Remover',
          aoClicar: () async {
            if (removendo) return;
            removendo = true;
            try {
              await agora<Object?>('cadastro.remove_grupo', {
                'prestador': prestador,
                'nome': nome,
              });
            } catch (e) {
              app.toast('$e', erro: true);
              return;
            } finally {
              removendo = false;
            }
            app.fecharEsta(d);
            refazer();
          },
          largura: TamanhosGrupos.botaoRemover.largura,
          altura: TamanhosGrupos.botaoRemover.altura,
          idLayout: 'TamanhosGrupos.botaoRemover',
        ),
      ],
      idLayout: 'Janela.grupos.Dialogo.4',
    ),
  );
}
