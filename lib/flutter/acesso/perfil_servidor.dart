import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'dart:math';

import 'package:flutter/foundation.dart' show kDebugMode, mapEquals;

import '../diagnostico.dart' show baiacuInstalado, raizDoBaiacu;
import 'credenciais_wts.dart';

/// Perfis de conexão do modo cliente, identificação do computador e a última escolha.
///
/// - Versão instalada (para todos os usuários do computador): cada usuário do Windows tem os
///   seus, protegidos pelo Windows na conta dele; os outros usuários não os veem nem usam.
/// - Versão portátil: tudo fica na pasta do programa e vai junto com ela para outro computador.
///   Os perfis ficam num arquivo comum da pasta: quem tem a pasta tem acesso a eles.
abstract final class PerfilServidor {
  static Future<String>? _dispositivo;

  /// Identificação deste computador para o servidor, lida uma vez por processo.
  static Future<String> get dispositivo => _dispositivo ??= _identificar();

  /// O isolate da conexão usa a identificação que a tela já leu: sem reler o arquivo a cada
  /// conexão e com a mesma identificação mesmo se a instalação mudar com o programa aberto
  /// (antes, desinstalar com o Modo Cliente aberto cadastrava um computador a cada teste).
  static void usarDispositivo(String id) => _dispositivo = Future.value(id);

  /// Portátil: os perfis não são cifrados para a conta do Windows (precisam abrir em outro
  /// computador).
  static bool get portatil => !baiacuInstalado;

  static File? _arquivoPerfis() =>
      _naPasta(portatil ? 'perfis-cliente.json' : 'perfis-cliente.dat');

  static Future<Map<String, Map<String, String>>> lerPerfis() async {
    final arquivo = _arquivoPerfis();
    if (arquivo != null && await arquivo.exists()) {
      if (await arquivo.length() > 1024 * 1024) {
        throw const FormatException(
          'O arquivo de perfis excede o tamanho permitido.',
        );
      }
      final guardado = await arquivo.readAsString();
      final instalada = !portatil;
      return Isolate.run(() {
        final texto = instalada ? desprotegerCredencial(guardado) : guardado;
        if (texto == null) throw const FormatException('Perfis indisponíveis.');
        final dados = jsonDecode(texto) as Map<String, dynamic>;
        return dados.map(
          (id, perfil) => MapEntry(
            id,
            (perfil as Map<String, dynamic>).cast<String, String>(),
          ),
        );
      });
    }
    return {
      'padrao': {'nome': 'Perfil padrão'},
    };
  }

  static Future<void> salvarPerfis(
    Map<String, Map<String, String>> perfis,
  ) async {
    final arquivo = _arquivoPerfis();
    if (arquivo == null)
      throw const FileSystemException('Pasta de perfis indisponível.');
    // Instalada: cifrado pelo Windows para a conta do usuário. Portátil: o texto como está.
    final texto = jsonEncode(perfis);
    final guardado = portatil
        ? texto
        : await Isolate.run(() => protegerCredencial(texto));
    await arquivo.parent.create(recursive: true);
    final provisoria = File('${arquivo.path}.$pid.tmp');
    await provisoria.writeAsString(guardado, flush: true);
    await provisoria.rename(arquivo.path);
  }

  /// Atualiza um perfil sobre a versão atual, inclusive entre sessões do Windows.
  static Future<Map<String, Map<String, String>>> atualizarPerfil(
    String id,
    Map<String, String>? perfil, {
    required bool jaExistia,
  }) async {
    final arquivo = _arquivoPerfis();
    if (arquivo == null) {
      throw const FileSystemException('Pasta de perfis indisponível.');
    }
    await arquivo.parent.create(recursive: true);
    final trava = await File('${arquivo.path}.lock')
        .open(mode: FileMode.append);
    try {
      await trava.lock(FileLock.blockingExclusive);
      final perfis = await lerPerfis();
      if (perfil != null) {
        if (jaExistia && !perfis.containsKey(id)) {
          throw const FileSystemException(
            'O perfil foi excluído em outra sessão.',
          );
        }
        perfis[id] = perfil;
      } else {
        perfis.remove(id);
      }
      await salvarPerfis(perfis);
      return perfis;
    } finally {
      await trava.close();
    }
  }

  static Future<String> _identificar() async {
    final aleatorio = Random.secure();
    final credencial = List.generate(
      32,
      (_) => aleatorio.nextInt(256).toRadixString(16).padLeft(2, '0'),
    ).join();
    final arquivo = _naPasta('dispositivo.txt');
    if (arquivo == null) return credencial;
    RandomAccessFile? guarda;
    try {
      await arquivo.parent.create(recursive: true);
      guarda = await File('${arquivo.path}.lock').open(mode: FileMode.append);
      await guarda.lock(FileLock.blockingExclusive);
      if (await arquivo.exists() && await arquivo.length() == 64) {
        final salvo = await arquivo.readAsString();
        if (RegExp(r'^[a-f0-9]{64}$').hasMatch(salvo)) return salvo;
      }
      final provisoria = File('${arquivo.path}.$pid.tmp');
      await provisoria.writeAsString(credencial, flush: true);
      await provisoria.rename(arquivo.path);
    } on FileSystemException {
      // O processo conserva a credencial enquanto estiver aberto.
    } finally {
      await guarda?.close();
    }
    return credencial;
  }

  static File? _naPasta(String nome) {
    final pasta = _pasta;
    if (pasta == null) return null;
    return File('${pasta.path}${Platform.pathSeparator}$nome');
  }

  /// Pasta do modo cliente:
  /// - portátil: `<pasta do programa>\cliente`, que vai junto com a pasta;
  /// - instalada: `%LOCALAPPDATA%\BaiacuNFSe`, a pasta que o Windows reserva a cada usuário (os
  ///   perfis só abrem na conta de quem os salvou; num servidor WTS, cada usuário tem os seus).
  static final Directory? _pasta = _escolherPasta();

  static Directory? _escolherPasta() {
    final sep = Platform.pathSeparator;
    if (Platform.environment['NFSE_PERFIS_CLIENTE'] case final pasta?
        when kDebugMode && pasta.isNotEmpty) {
      return Directory(pasta);
    }
    // Os testes nunca tocam nos perfis de verdade.
    if (Platform.environment['FLUTTER_TEST'] == 'true') {
      return Directory('${Directory.systemTemp.path}${sep}baiacu_cliente_teste');
    }
    if (portatil) {
      try {
        return Directory('${raizDoBaiacu()}${sep}cliente');
      } on StateError {
        return null;
      }
    }
    final local = Platform.environment['LOCALAPPDATA'];
    if (local == null || local.isEmpty) return null;
    return Directory('$local${sep}BaiacuNFSe');
  }

  /// Última escolha na tela de acesso (modo, perfil e tipo de conexão), por usuário do
  /// Windows, junto dos perfis. O executável lê o modo antes de abrir a janela: com "cliente",
  /// o Baiacu abre direto no Modo Cliente.
  static File? _arquivoEscolha() => _naPasta('ultimo-acesso.json');

  static Future<Map<String, String>> lerUltimaEscolha() async {
    try {
      final arquivo = _arquivoEscolha();
      if (arquivo == null ||
          !await arquivo.exists() ||
          await arquivo.length() > 4096) {
        return const {};
      }
      final dados = jsonDecode(await arquivo.readAsString());
      if (dados is! Map<String, dynamic>) return const {};
      return {
        for (final item in dados.entries)
          if (item.value is String) item.key: item.value as String,
      };
    } on FileSystemException {
      return const {};
    } on FormatException {
      return const {};
    }
  }

  /// Guarda o modo e, no cliente, o perfil e o tipo de conexão usados. Falhar aqui não impede
  /// nada: na próxima vez, o Baiacu só não lembra a escolha.
  static Future<void> salvarUltimaEscolha({
    required bool cliente,
    String? perfil,
    String? rota,
  }) async {
    final arquivo = _arquivoEscolha();
    if (arquivo == null) return;
    try {
      final atual = await lerUltimaEscolha();
      final escolha = {
        ...atual,
        'modo': cliente ? 'cliente' : 'normal',
        'perfil': ?perfil,
        'rota': ?rota,
      };
      if (mapEquals(atual, escolha)) return;
      await arquivo.parent.create(recursive: true);
      final provisoria = File('${arquivo.path}.$pid.tmp');
      // Sem espaços: o executável procura o texto "modo":"cliente".
      await provisoria.writeAsString(jsonEncode(escolha), flush: true);
      await provisoria.rename(arquivo.path);
    } on FileSystemException {
      // Sem a pasta do perfil, a escolha não fica guardada.
    }
  }
}
