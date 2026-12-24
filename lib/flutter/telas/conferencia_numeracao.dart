/// A janela "Conferir numeração" (Configurações › Ambiente): em destaque, só o que decide (a
/// próxima DPS, antes e depois, e o porquê). O resto da conferência fica em "Ver detalhes".
library;

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';

/// O que a conferência do núcleo (`emissao.conferir_numeracao`) quer dizer para quem lê.
class ResumoNumeracao {
  /// Há o que ajustar.
  final bool muda;

  /// A próxima DPS hoje e depois do ajuste (iguais quando não muda).
  final String antes, depois;
  final String frase;

  /// "19/12/2026 06:48": até quando o Cofre conhece as notas.
  final String cofreEm;
  final String serie;

  /// Rótulo e valor, só do que existe nesta conferência.
  final List<(String, String)> detalhes;

  const ResumoNumeracao._({
    required this.muda,
    required this.antes,
    required this.depois,
    required this.frase,
    required this.cofreEm,
    required this.serie,
    required this.detalhes,
  });

  /// Até este tamanho os números cabem na própria frase; acima, ficam nos detalhes.
  static const _cabeNaFrase = 40;

  factory ResumoNumeracao.de(Map<String, dynamic> r) {
    int inteiro(String chave) => (r[chave] as num?)?.toInt() ?? 0;
    // "12-14, 20" vira "12 a 14, 20".
    String faixas(String chave) => '${r[chave] ?? ''}'.replaceAll('-', ' a ');
    String lista(String chave) => ((r[chave] as List?) ?? const []).join(', ');

    final quantidade = inteiro('quantidade_devolvida');
    // Sem o campo (núcleo antigo), vale a quantidade devolvida.
    final muda = r['muda'] as bool? ?? quantidade > 0;
    final antes = '${r['proximo_antes'] ?? ''}';
    final depois = muda ? '${r['proximo_depois'] ?? ''}' : antes;
    final voltam = faixas('devolvidos');
    final livres = faixas('livres_abaixo');
    final serie = '${r['serie'] ?? ''}';
    final naFrase = voltam.length <= _cabeNaFrase;

    final String frase;
    if (!muda) {
      frase = 'A numeração está certa. Não há nada para ajustar.';
    } else if (quantidade > 0) {
      frase =
          (quantidade == 1
              ? '1 número ficou sem nota e volta a ser usado'
              : '$quantidade números ficaram sem nota e voltam a ser usados') +
          (naFrase ? ': $voltam.' : '.');
    } else if (antes != depois) {
      frase = 'Pelas notas do Cofre, o próximo número livre é o $depois.';
    } else {
      frase = 'A próxima DPS não muda. O ajuste acerta os números que vêm depois dela.';
    }

    final outrasSeries = ((r['notas_por_serie'] as Map?) ?? const {}).entries
        .where((e) => e.key != serie)
        .map((e) => '${e.key} (${e.value})')
        .join(', ');
    final cofre = dataHora('${r['cofre_em_dia_desde'] ?? ''}');
    return ResumoNumeracao._(
      muda: muda,
      antes: antes,
      depois: depois,
      frase: frase,
      cofreEm: cofre.length == 19 ? cofre.substring(0, 16) : cofre,
      serie: serie,
      detalhes: [
        for (final (rotulo, valor) in [
          ('Notas nesta série', '${inteiro('dps_com_nota_na_serie')}'),
          ('Voltam a ser usados', quantidade > 0 && !naFrase ? voltam : ''),
          ('Números livres', livres == voltam && quantidade > 0 ? '' : livres),
          // Os livres são usados primeiro; depois deles, a contagem segue daqui.
          ('Depois dos livres', livres.isEmpty ? '' : 'continua na ${inteiro(muda ? 'contador_depois' : 'contador_antes') + 1}'),
          ('Deixam de ser livres', faixas('retirados')),
          ('Podem ter chegado à SEFIN', lista('dps_incertas')),
          ('Cancelados sem nota', lista('canceladas_conferidas_pelo_cofre')),
          ('Outra sequência (não conta)', faixas('outra_sequencia')),
          ('Outras séries (não contam)', outrasSeries),
        ])
          if (valor.isNotEmpty) (rotulo, valor),
      ],
    );
  }
}

/// Monta a janela. [aoAjustar] só é chamado quando há o que ajustar; com [impedido] (o motivo),
/// o botão fica apagado e explica por quê.
Dialogo janelaNumeracao(
  App app,
  Map<String, dynamic> conferencia, {
  required String ambiente,
  required VoidCallback aoAjustar,
  String? impedido,
}) {
  final resumo = ResumoNumeracao.de(conferencia);
  var aberto = false;
  late final Dialogo d;
  d = Dialogo(
    titulo: (_) => LinhaTitulo([
      const Icon(Icons.fact_check_outlined),
      textoTitulo('Conferir numeração'),
    ], espaco: 10),
    largura: TamanhosConfiguracoes.janelaNumeracao.largura,
    conteudo: (context) {
      final esquema = Theme.of(context).colorScheme;
      final apagado = esquema.onSurfaceVariant;
      return col(
        [
          _cartao(resumo, ambiente, esquema),
          if (aberto) _detalhes(resumo, apagado),
          Tx(
            'Conferido com o Cofre de ${resumo.cofreEm}. Se emitiu por outro sistema depois disso, '
            'sincronize o Cofre antes.',
            tam: Letra.apoio,
            cor: apagado,
            largura: TamanhosConfiguracoes.rotuloConferenciaNumeracaoNota.largura,
            altura: TamanhosConfiguracoes.rotuloConferenciaNumeracaoNota.altura,
            idLayout: 'TamanhosConfiguracoes.rotuloConferenciaNumeracaoNota',
          ),
        ],
        justa: true,
        espaco: Medida.espacoEntreLinhas,
        cruzado: CrossAxisAlignment.stretch,
        idLayout: 'Grupo.config.col.conferirNumeracao',
      );
    },
    acaoEsquerda: (_) => Botao.texto(
      aberto ? 'Esconder detalhes' : 'Ver detalhes',
      icone: aberto ? Icons.expand_less : Icons.expand_more,
      aoClicar: () {
        aberto = !aberto;
        d.atualizar();
      },
      largura: TamanhosConfiguracoes.botaoDetalhesNumeracao.largura,
      altura: TamanhosConfiguracoes.botaoDetalhesNumeracao.altura,
      idLayout: 'TamanhosConfiguracoes.botaoDetalhesNumeracao',
    ),
    acoes: (_) => [
      if (!resumo.muda)
        Botao(
          'Fechar',
          aoClicar: () => app.fecharEsta(d),
          largura: TamanhosConfiguracoes.botaoCancelar.largura,
          altura: TamanhosConfiguracoes.botaoCancelar.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar',
        )
      else ...[
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(d),
          largura: TamanhosConfiguracoes.botaoCancelar.largura,
          altura: TamanhosConfiguracoes.botaoCancelar.altura,
          idLayout: 'TamanhosConfiguracoes.botaoCancelar',
        ),
        Botao(
          'Ajustar numeração',
          icone: Icones.confirmar,
          desabilitado: impedido != null,
          dica: impedido,
          aoClicar: () {
            app.fecharEsta(d);
            aoAjustar();
          },
          largura: TamanhosConfiguracoes.botaoDevolverNumeros.largura,
          altura: TamanhosConfiguracoes.botaoDevolverNumeros.altura,
          idLayout: 'TamanhosConfiguracoes.botaoDevolverNumeros',
        ),
      ],
    ],
    idLayout: 'Janela.config.Dialogo.conferirNumeracao',
  );
  return d;
}

Widget _cartao(ResumoNumeracao r, String ambiente, ColorScheme esquema) {
  final apagado = esquema.onSurfaceVariant;
  final muda = r.antes != r.depois;
  return Ct(
    padding: const EdgeInsets.fromLTRB(16, 12, 16, 14),
    cor: esquema.surface,
    raio: BorderRadius.circular(10),
    borda: Border.all(color: esquema.outlineVariant),
    idLayout: 'Cartao.config.numeracao',
    child: col(
      [
        lin(
          [
            const Expanded(
              child: Tx('Próxima DPS', peso: FontWeight.w600, idLayout: 'Texto.config.numeracao.proxima'),
            ),
            Tx(
              '${ambRotulos[ambiente]}, série ${r.serie}',
              tam: Letra.apoio,
              cor: apagado,
              idLayout: 'Texto.config.numeracao.serie',
            ),
          ],
          espaco: Medida.espacoEntreCampos,
          idLayout: 'Grupo.config.numeracao.cabecalho',
        ),
        lin(
          [
            if (muda) ...[
              Tx(r.antes, tam: Letra.numeroEmDestaque, cor: apagado, idLayout: 'Texto.config.numeracao.antes'),
              Ico(Icons.arrow_forward, tamanho: 18, cor: apagado, idLayout: 'Icone.config.numeracao.seta'),
            ],
            Tx(
              r.depois,
              tam: Letra.numeroEmDestaque,
              peso: FontWeight.w700,
              cor: esquema.primary,
              idLayout: 'Texto.config.numeracao.depois',
            ),
          ],
          espaco: 10,
          idLayout: 'Grupo.config.numeracao.numeros',
        ),
        lin(
          [
            if (!r.muda)
              Ico(Icons.check_circle, tamanho: 16, cor: Colors.green.shade700, idLayout: 'Icone.config.numeracao.certa'),
            Expanded(
              child: Tx(
                r.frase,
                largura: TamanhosConfiguracoes.rotuloConferenciaNumeracao.largura,
                altura: TamanhosConfiguracoes.rotuloConferenciaNumeracao.altura,
                idLayout: 'TamanhosConfiguracoes.rotuloConferenciaNumeracao',
              ),
            ),
          ],
          espaco: 8,
          idLayout: 'Grupo.config.numeracao.frase',
        ),
      ],
      justa: true,
      espaco: 6,
      cruzado: CrossAxisAlignment.stretch,
      idLayout: 'Grupo.config.numeracao.cartao',
    ),
  );
}

Widget _detalhes(ResumoNumeracao r, Color apagado) => Padding(
  padding: const EdgeInsets.symmetric(horizontal: 16),
  child: Table(
    columnWidths: const {0: IntrinsicColumnWidth(), 1: FlexColumnWidth()},
    children: [
      for (final (rotulo, valor) in r.detalhes)
        TableRow(
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(0, 4, 16, 4),
              child: Tx(rotulo, cor: apagado, idLayout: 'Texto.config.numeracao.rotulo'),
            ),
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 4),
              child: Tx(valor, idLayout: 'Texto.config.numeracao.valor'),
            ),
          ],
        ),
    ],
  ),
);
