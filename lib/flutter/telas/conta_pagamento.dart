/// O nome de uma conta de pagamento: a de controle que a pessoa cria para um cliente (Gerenciar clientes ›
/// Nova conta) ou uma que já existe ("Editar nome"). As contas dos serviços nascem sozinhas.
library;

import 'dart:async';

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';
import 'pagamentos_dados.dart';

/// Verde do ✓ e do pagamento confirmado (o mesmo do "Quitado").
Color get corConfirmar => Colors.green.shade700;

/// Cria uma conta de controle para o cliente [documento] (em branco: ele não tem) de nome [cliente], ou
/// altera o nome de [conta].
void abrirContaDePagamento(
  App app, {
  required String documento,
  required String cliente,
  ContaPagamento? conta,
  required VoidCallback aoSalvar,
}) {
  late final Dialogo d;
  late final TextEditingController campoNome;
  late final FocusNode focoDoNome;
  var enviando = false;
  var semNome = false;

  Future<void> salvar() async {
    if (enviando) return;
    if (campoNome.text.trim().isEmpty) {
      semNome = true;
      d.atualizar();
      app.toast('Informe o nome da conta.', erro: true);
      app.focar(focoDoNome);
      return;
    }
    enviando = true;
    d.atualizar();
    try {
      await chamar<Map>('pagamentos.salvar_conta', {
        'prestador': app.prestador,
        'conta': {
          'id': conta?.id,
          'de': ?conta?.nome,
          'tomador': documento,
          'tomador_nome': cliente,
          'nome': campoNome.text.trim().toUpperCase(),
        },
      });
      app.fecharEsta(d);
      app.toast(conta == null ? 'Conta criada.' : 'Nome da conta alterado.');
      aoSalvar();
    } catch (e) {
      enviando = false;
      d.atualizar();
      app.toast(e is ErroNucleo ? e.msg : '$e', erro: true);
    }
  }

  final largura = TamanhosPagamentos.janelaLancamento.largura!;
  d = Dialogo(
    titulo: (_) => app.tituloComX(
      lin(
        [
          Ico(conta == null ? Icones.incluir : Icones.editar, idLayout: 'ContaPagamento.icone'),
          Flexible(child: textoTitulo(conta == null ? 'Nova conta' : 'Editar nome')),
        ],
        idLayout: 'Grupo.contaPagamento.titulo',
      ),
    ),
    largura: largura,
    conteudo: (context) {
      final cores = Theme.of(context).colorScheme;
      return col(
        [
          Tx(
            'Cliente: $cliente',
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            linhas: 1,
            corte: TextOverflow.ellipsis,
            dica: cliente,
            idLayout: 'ContaPagamento.nomeDoCliente',
          ),
          CampoTexto(
            controle: campoNome,
            foco: focoDoNome,
            rotulo: 'Nome da conta',
            largura: largura,
            maximo: 200,
            ocultarContador: true,
            desabilitado: enviando,
            mascara: (t) => t.toUpperCase(),
            comErro: semNome,
            aoMudar: (_) {
              if (!semNome) return;
              semNome = false;
              d.atualizar();
            },
            aoEnviar: (_) => unawaited(salvar()),
            idLayout: 'ContaPagamento.nome',
          ),
          Tx(
            conta?.deServico ?? false
                ? 'Conta do serviço ${conta!.servicoNome}. O nome dela é só para Pagamentos: o serviço não '
                      'muda.'
                : 'Conta de controle: serve para o que não vem de uma nota, como um acordo ou um '
                      'empréstimo. As notas entram sozinhas na conta do serviço delas.',
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            idLayout: 'ContaPagamento.explicacao',
          ),
        ],
        justa: true,
        idLayout: 'Grupo.contaPagamento',
      );
    },
    acoes: (_) => [
      Botao.texto(
        'Cancelar',
        aoClicar: () => app.fecharEsta(d),
        idLayout: 'ContaPagamento.cancelar',
      ),
      Botao(
        'Salvar',
        icone: Icones.confirmar,
        desabilitado: enviando,
        aoClicar: salvar,
        idLayout: 'ContaPagamento.salvar',
      ),
    ],
    idLayout: 'Janela.contaPagamento',
  );
  campoNome = d.texto(conta?.nome ?? '');
  focoDoNome = d.foco();
  registrar(
    'Conta de pagamento: janela aberta (${conta == null ? 'conta nova' : 'conta ${conta.id}'}).',
  );
  app.mostrarDialogo(d);
  app.focar(focoDoNome);
}
