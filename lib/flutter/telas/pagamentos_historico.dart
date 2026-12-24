/// O histórico de Pagamentos: quem fez o quê e quando, numa conta ou em todas as de um cliente. O núcleo
/// anota cada mudança (`pagamentos.rs`, `anotar`); aqui só se lê.
library;

import 'dart:async';

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';

class _Feito {
  _Feito(Map<Object?, Object?> m)
    : acao = '${m['acao']}',
      alvo = '${m['alvo'] ?? ''}',
      conta = '${m['conta'] ?? ''}',
      detalhe = '${m['detalhe'] ?? ''}',
      quem = switch ('${m['quem'] ?? ''}') {
        '' => 'Baiacu (automático)',
        final nome => nome,
      },
      quando = diaEHora('${m['quando'] ?? ''}');

  final String acao, alvo, conta, detalhe, quem, quando;
  late final busca = TextoDeBusca('$acao $alvo $conta $detalhe $quem $quando');
}

/// "2026-12-22T15:30:12" -> "22/12/2026 15:30".
String diaEHora(String iso) {
  final [dia, ...hora] = iso.split('T');
  final h = hora.firstOrNull ?? '';
  return '${dataIsoParaBr(dia)}${h.length >= 5 ? ' ${h.substring(0, 5)}' : ''}';
}

/// Abre o histórico. [filtro]: `{conta}` ou `{tomador, tomador_nome}`, como em `pagamentos.historico`;
/// [situa]: de quem ele é; [comConta]: diz também de que conta é cada linha (o crédito não é de nenhuma).
void abrirHistorico(
  App app, {
  required String situa,
  required Map<String, Object?> filtro,
  bool comConta = false,
}) {
  late final Dialogo d;
  late final TextEditingController busca;
  late final ScrollController rolagem;
  var todos = const <_Feito>[];
  var vistos = const <_Feito>[];
  var mais = false;
  var lendo = true;
  var erro = '';

  void filtrar() {
    final termos = termosBusca(busca.text);
    final consulta = termos.join();
    vistos = termos.isEmpty
        ? todos
        : [
            for (final f in todos)
              if (f.busca.casa(consulta, termos)) f,
          ];
  }

  Widget linha(BuildContext context, _Feito f) {
    final cores = Theme.of(context).colorScheme;
    Widget apoio(String texto, String id) => Tx(
      texto,
      tam: Letra.apoio,
      cor: cores.onSurfaceVariant,
      idLayout: 'Pagamentos.historico.$id',
    );
    return Ct(
      borda: Border(bottom: BorderSide(color: cores.outlineVariant)),
      padding: const EdgeInsets.fromLTRB(12, 8, 12 + Rolagem.larguraDaBarra, 8),
      child: lin(
        [
          Ct(largura: 112, child: apoio(f.quando, 'quando')),
          Expanded(
            child: col(
              [
                Tx(
                  [f.acao, if (f.alvo.isNotEmpty) f.alvo].join('  ·  '),
                  peso: FontWeight.w600,
                  idLayout: 'Pagamentos.historico.acao',
                ),
                if (f.detalhe.isNotEmpty) Tx(f.detalhe, idLayout: 'Pagamentos.historico.detalhe'),
                apoio(
                  [
                    'Por ${f.quem}',
                    if (comConta && f.conta.isNotEmpty) 'Conta: ${f.conta}',
                  ].join('  ·  '),
                  'quem',
                ),
              ],
              espaco: 2,
              justa: true,
              idLayout: 'Grupo.pagamentos.historico.textos',
            ),
          ),
        ],
        cruzado: CrossAxisAlignment.start,
        idLayout: 'Grupo.pagamentos.historico.linha',
      ),
    );
  }

  d = Dialogo(
    titulo: (_) => app.tituloComX(
      lin(
        [
          const Ico(Icones.historico, idLayout: 'Pagamentos.historico.icone'),
          Flexible(child: textoTitulo('Histórico')),
        ],
        idLayout: 'Grupo.pagamentos.historico.titulo',
      ),
    ),
    largura: TamanhosPagamentos.janelaHistorico.largura,
    conteudo: (context) {
      final cores = Theme.of(context).colorScheme;
      return SizedBox(
        height: TamanhosPagamentos.alturaConta,
        child: col(
          [
            Tx(
              situa,
              tam: Letra.apoio,
              cor: cores.onSurfaceVariant,
              linhas: 1,
              corte: TextOverflow.ellipsis,
              dica: situa.replaceAll('  •  ', '\n'),
              idLayout: 'Pagamentos.historico.situa',
            ),
            CampoTexto(
              controle: busca,
              rotulo: 'Pesquisar nota, ação, valor ou pessoa',
              iconePrefixo: const Icon(Icons.search),
              largura: TamanhosPagamentos.buscaNaConta.largura,
              aoMudar: (_) {
                filtrar();
                d.atualizar();
              },
              idLayout: 'Pagamentos.historico.busca',
            ),
            Expanded(
              child: Ct(
                borda: Border.all(color: cores.outlineVariant),
                raio: BorderRadius.circular(10),
                child: vistos.isEmpty
                    ? Center(
                        child: Tx(
                          lendo
                              ? 'Lendo…'
                              : erro.isNotEmpty
                              ? erro
                              : todos.isEmpty
                              ? 'Nada registrado ainda.'
                              : 'Nada encontrado.',
                          cor: erro.isNotEmpty ? cores.error : cores.onSurfaceVariant,
                          idLayout: 'Pagamentos.historico.vazio',
                        ),
                      )
                    : Scrollbar(
                        controller: rolagem,
                        child: ListView.builder(
                          controller: rolagem,
                          itemCount: vistos.length,
                          itemBuilder: (context, i) => KeyedSubtree(
                            key: ObjectKey(vistos[i]),
                            child: linha(context, vistos[i]),
                          ),
                        ),
                      ),
              ),
            ),
            if (mais)
              Tx(
                'Aqui estão os ${todos.length} registros mais novos.',
                tam: Letra.apoio,
                cor: cores.onSurfaceVariant,
                idLayout: 'Pagamentos.historico.mais',
              ),
          ],
          idLayout: 'Grupo.pagamentos.historico',
        ),
      );
    },
    acoes: (_) => [
      Botao.texto(
        'Fechar',
        aoClicar: () => app.fecharEsta(d),
        idLayout: 'Pagamentos.historico.fechar',
      ),
    ],
    idLayout: 'Janela.pagamentos.historico',
  );

  Future<void> ler() async {
    try {
      final r = await chamar<Map>('pagamentos.historico', {'prestador': app.prestador, ...filtro});
      if (!d.aberto) return;
      todos = [for (final m in (r['linhas'] as List? ?? const [])) _Feito(m as Map)];
      mais = r['mais'] == true;
      filtrar();
      registrar('Pagamentos: histórico aberto (${todos.length} linha(s)).');
    } catch (e) {
      if (!d.aberto) return;
      erro = 'Não foi possível ler o histórico: ${e is ErroNucleo ? e.msg : e}';
      registrar(erro, nivel: 'error');
    }
    lendo = false;
    d.atualizar();
  }

  busca = d.texto();
  rolagem = ScrollController();
  d.aoDescartar(rolagem.dispose);
  app.mostrarDialogo(d);
  unawaited(ler());
}
