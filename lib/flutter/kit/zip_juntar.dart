/// Junta arquivos a um .zip já pronto sem descompactar o que ele tem. Serve ao navegador, que
/// recebe do servidor o .zip das notas e os relatórios em separado e baixa tudo num arquivo só.
library;

import 'dart:convert';
import 'dart:typed_data';

const _l = Endian.little;
const _fimDoIndice = 0x06054b50;
const _localizadorZip64 = 0x07064b50;

final Uint32List _tabelaCrc = () {
  final t = Uint32List(256);
  for (var n = 0; n < 256; n++) {
    var c = n;
    for (var k = 0; k < 8; k++) {
      c = (c & 1) != 0 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1;
    }
    t[n] = c;
  }
  return t;
}();

/// CRC-32 do zip (o mesmo polinômio do zlib).
int crc32(List<int> dados) {
  var c = 0xFFFFFFFF;
  for (final b in dados) {
    c = _tabelaCrc[(c ^ b) & 0xFF] ^ (c >>> 8);
  }
  return (c ^ 0xFFFFFFFF) & 0xFFFFFFFF;
}

/// Onde começa o fim do índice central (-1 se não achou um fim coerente com o tamanho).
int _acharFim(Uint8List zip) {
  if (zip.length < 22) return -1;
  final v = ByteData.sublistView(zip);
  final menor = zip.length - 22 - 0xFFFF;
  for (var i = zip.length - 22; i >= 0 && i >= menor; i--) {
    if (v.getUint32(i, _l) == _fimDoIndice &&
        i + 22 + v.getUint16(i + 20, _l) == zip.length) {
      return i;
    }
  }
  return -1;
}

/// [zip] com os arquivos de [novos] (caminho dentro do .zip -> conteúdo) no fim, sem
/// compressão. Sem [zip], monta um .zip só com os novos. Devolve nulo se o .zip não for do
/// formato simples (ZIP64, vários discos, índice incoerente) ou se passar dos limites dele:
/// quem chamou baixa os arquivos à parte.
Uint8List? juntarAoZip(
  Uint8List? zip,
  Map<String, Uint8List> novos, {
  DateTime? quando,
}) {
  final atual = zip ?? Uint8List(0);
  var inicioIndice = 0, tamanhoIndice = 0, total = 0;
  if (atual.isNotEmpty) {
    final fim = _acharFim(atual);
    if (fim < 0) return null;
    final v = ByteData.sublistView(atual);
    if (v.getUint16(fim + 4, _l) != 0 || v.getUint16(fim + 6, _l) != 0) return null;
    total = v.getUint16(fim + 10, _l);
    tamanhoIndice = v.getUint32(fim + 12, _l);
    inicioIndice = v.getUint32(fim + 16, _l);
    if (total == 0xFFFF ||
        tamanhoIndice == 0xFFFFFFFF ||
        inicioIndice == 0xFFFFFFFF ||
        v.getUint16(fim + 8, _l) != total ||
        inicioIndice + tamanhoIndice != fim) {
      return null;
    }
    if (fim >= 20 && v.getUint32(fim - 20, _l) == _localizadorZip64) return null;
  }
  if (total + novos.length > 0xFFFF) return null;

  final q = quando ?? DateTime.now();
  final hora = (q.hour << 11) | (q.minute << 5) | (q.second ~/ 2);
  final data = (((q.year - 1980).clamp(0, 127)) << 9) | (q.month << 5) | q.day;

  final locais = BytesBuilder(copy: false);
  final indice = BytesBuilder(copy: false);
  var deslocamento = inicioIndice;
  for (final MapEntry(key: caminho, value: dados) in novos.entries) {
    final nome = utf8.encode(caminho);
    final crc = crc32(dados);
    final local = ByteData(30)
      ..setUint32(0, 0x04034b50, _l)
      ..setUint16(4, 20, _l) // versão necessária: 2.0
      ..setUint16(6, 0x0800, _l) // nome em UTF-8
      ..setUint16(8, 0, _l) // sem compressão
      ..setUint16(10, hora, _l)
      ..setUint16(12, data, _l)
      ..setUint32(14, crc, _l)
      ..setUint32(18, dados.length, _l)
      ..setUint32(22, dados.length, _l)
      ..setUint16(26, nome.length, _l)
      ..setUint16(28, 0, _l);
    final central = ByteData(46)
      ..setUint32(0, 0x02014b50, _l)
      ..setUint16(4, 20, _l)
      ..setUint16(6, 20, _l)
      ..setUint16(8, 0x0800, _l)
      ..setUint16(10, 0, _l)
      ..setUint16(12, hora, _l)
      ..setUint16(14, data, _l)
      ..setUint32(16, crc, _l)
      ..setUint32(20, dados.length, _l)
      ..setUint32(24, dados.length, _l)
      ..setUint16(28, nome.length, _l)
      ..setUint32(42, deslocamento, _l);
    locais
      ..add(local.buffer.asUint8List())
      ..add(nome)
      ..add(dados);
    indice
      ..add(central.buffer.asUint8List())
      ..add(nome);
    deslocamento += 30 + nome.length + dados.length;
  }
  final novoTamanhoIndice = tamanhoIndice + indice.length;
  if (deslocamento + novoTamanhoIndice > 0xFFFFFFFF) return null;
  final fim = ByteData(22)
    ..setUint32(0, _fimDoIndice, _l)
    ..setUint16(8, total + novos.length, _l)
    ..setUint16(10, total + novos.length, _l)
    ..setUint32(12, novoTamanhoIndice, _l)
    ..setUint32(16, deslocamento, _l);
  return (BytesBuilder(copy: false)
        ..add(Uint8List.sublistView(atual, 0, inicioIndice))
        ..add(locais.takeBytes())
        ..add(Uint8List.sublistView(atual, inicioIndice, inicioIndice + tamanhoIndice))
        ..add(indice.takeBytes())
        ..add(fim.buffer.asUint8List()))
      .takeBytes();
}
