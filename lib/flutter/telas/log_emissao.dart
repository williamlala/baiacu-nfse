import 'package:flutter/material.dart';

import '../app/app.dart';
import '../app/sistema.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';

const _hora = Tamanho(largura: 106, altura: null, id: 'Emitir.log.hora');

String _nomeEtapa(String etapa) => switch (etapa) {
  'run' => 'Processamento da emissão',
  'build' => 'Montagem da DPS',
  'validate' => 'Validação do XML',
  'sign' => 'Assinatura digital',
  'payload' => 'Preparação do envio',
  'send' => 'Envio à SEFIN',
  'consult_dps' => 'Consulta da DPS na SEFIN',
  'get_nfse' => 'Download da NFS-e',
  'dps_update' => 'Atualização da numeração',
  _ => etapa,
};

void mostrarLogEmissao(
  App app, {
  required String mensagem,
  required Object? registro,
  String? caminho,
  Object? statusHttp,
}) {
  final log = registro is Map ? registro : const {};
  final arquivo =
      (log['arquivo'] as String?) ?? caminho?.split(RegExp(r'[/\\]')).last;
  final inicio = log['inicio'] as String?;
  final eventos = log['etapas'];
  final etapas = [
    if (eventos is List)
      for (final evento in eventos)
        if (evento is Map &&
            evento['etapa'] is String &&
            evento['horario'] is String)
          (
            nome: _nomeEtapa(evento['etapa'] as String),
            horario: (evento['horario'] as String).split('T').last,
          ),
  ];
  final http = statusHttp is int ? 'HTTP $statusHttp' : null;
  final mostrarHttp = http != null && !mensagem.contains(http);
  final texto = [
    'Log da emissão',
    if (inicio != null) dataHora(inicio),
    if (arquivo != null && arquivo.isNotEmpty) arquivo,
    if (mostrarHttp) http,
    mensagem,
    if (log['erro'] case final String erro) 'Código do erro $erro',
    for (final etapa in etapas) '${etapa.horario}  ${etapa.nome}',
  ].join('\n');

  app.mostrarDialogo(
    Dialogo(
      titulo: (_) => app.tituloComX('Log da emissão'),
      largura: 580,
      conteudo: (context) {
        final cores = Theme.of(context).colorScheme;
        return col(
          [
            if (inicio != null)
              Tx(
                dataHora(inicio),
                cor: cores.onSurfaceVariant,
                idLayout: 'Emitir.log.inicio',
              ),
            Ct(
              cor: cores.errorContainer,
              raio: BorderRadius.circular(10),
              padding: const EdgeInsets.all(12),
              child: col(
                [
                  if (mostrarHttp)
                    Tx(
                      http,
                      peso: FontWeight.w600,
                      cor: cores.onErrorContainer,
                      idLayout: 'Emitir.log.http',
                    ),
                  Tx(
                    mensagem,
                    selecionavel: true,
                    cor: cores.onErrorContainer,
                    idLayout: 'Emitir.log.mensagem',
                  ),
                ],
                justa: true,
                largura: double.infinity,
                espaco: 4,
                idLayout: 'Grupo.emitir.log.erro',
              ),
            ),
            if (etapas.isNotEmpty)
              Ct(
                cor: cores.surfaceContainerLow,
                raio: BorderRadius.circular(10),
                padding: const EdgeInsets.all(12),
                child: col(
                  [
                    Tx(
                      'Etapas da emissão',
                      peso: FontWeight.w600,
                      idLayout: 'Emitir.log.tituloEtapas',
                    ),
                    for (final (i, etapa) in etapas.indexed)
                      lin(
                        [
                          Tx(
                            etapa.horario,
                            largura: _hora.largura,
                            altura: _hora.altura,
                            cor: cores.onSurfaceVariant,
                            tam: Letra.apoio,
                            idLayout: '${_hora.id}.$i',
                          ),
                          Expanded(
                            child: Tx(
                              etapa.nome,
                              idLayout: 'Emitir.log.etapa.$i',
                            ),
                          ),
                        ],
                        espaco: Medida.espacoEntreCampos,
                        idLayout: 'Grupo.emitir.log.linha.$i',
                      ),
                  ],
                  justa: true,
                  espaco: 8,
                  idLayout: 'Grupo.emitir.log.etapas',
                ),
              ),
            if (arquivo != null && arquivo.isNotEmpty)
              Tx(
                arquivo,
                selecionavel: true,
                cor: cores.onSurfaceVariant,
                tam: Letra.apoio,
                idLayout: 'Emitir.log.arquivo',
              ),
          ],
          justa: true,
          idLayout: 'Grupo.emitir.log.conteudo',
        );
      },
      acoes: (_) => [
        Botao.texto(
          'Copiar log',
          icone: Icons.copy,
          aoClicar: () => copiar(app, texto),
          idLayout: 'Emitir.log.copiar',
        ),
      ],
      idLayout: 'Janela.emitir.LogDaEmissao',
    ),
  );
}
