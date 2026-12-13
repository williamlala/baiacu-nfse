import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart' show kDebugMode;

import '../diagnostico.dart';
import '../kit/arquivos.dart';
import 'transporte_painel.dart';

export '../kit/arquivos.dart' show escolherPasta, salvarArquivo;

String get codigoInstalacao => '';

/// Só no navegador a página pode ser recarregada pelo vigia do desenho.
bool painelRecarregadoPeloVigia() => false;

Future<TransportePainel> abrirTransporte(IniciarProcesso? iniciar) async {
  final dev = Platform.environment['BAIACU_SERVIDOR_EXE'];
  final pasta = File(Platform.resolvedExecutable).parent.parent.path;
  final exe = kDebugMode && dev != null && dev.isNotEmpty
      ? dev
      : '$pasta${Platform.pathSeparator}baiacu_servico.exe';
  final Process processo;
  try {
    processo = await (iniciar ?? Process.start)(exe, const ['--painel-ponte']);
  } on ProcessException catch (erro) {
    Diagnostico.registrar('servidor', 'ponte', 'falha_${erro.errorCode}');
    throw FalhaTransportePainel(
      erro.errorCode == 740
          ? 'Abra o painel pelo atalho do Baiacu NFS-e Server e permita o acesso de administrador.'
          : 'O Baiacu NFS-e Server não foi encontrado. Reinstale o servidor.',
    );
  }
  unawaited(processo.stdin.done.then<void>((_) {}, onError: (Object _) {}));
  unawaited(
    processo.stderr
        .transform(const Utf8Decoder(allowMalformed: true))
        .transform(const LineSplitter())
        .forEach(
          (_) =>
              Diagnostico.registrar('servidor', 'ponte', 'diagnostico_nativo'),
        ),
  );
  return (
    linhas: processo.stdout
        .transform(const Utf8Decoder(allowMalformed: true))
        .transform(const LineSplitter()),
    enviar: processo.stdin.writeln,
    fechar: () => unawaited(processo.stdin.close()),
  );
}

Future<ArquivoPainel?> escolherBackup() async {
  final caminho = await escolherArquivo(
    titulo: 'Escolher backup (.zip)',
    extensoes: const ['zip'],
  );
  return caminho == null ? null : (nome: caminho, arquivo: caminho);
}

/// Só o navegador envia o backup: o painel local abre o arquivo diretamente.
int tamanhoDoBackup(ArquivoPainel arquivo) => 0;

Future<void> enviarBackup(String url, ArquivoPainel arquivo) =>
    throw UnsupportedError('O painel local abre o arquivo diretamente.');

Future<bool> backupInteiroNoServidor(String url, int tamanho) async => false;

String identidadeDoBackup(ArquivoPainel arquivo) => arquivo.nome;

void baixarArquivo(String url) =>
    throw UnsupportedError('O painel local grava o arquivo diretamente.');
