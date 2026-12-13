import 'dart:ffi';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

import '../canal_nucleo.dart';

final class _Dados extends Struct {
  @Uint32()
  external int tamanho;
  external Pointer<Uint8> bytes;
}

typedef _ProtegerNativo = Int32 Function(
  Pointer<_Dados>,
  Pointer<Utf16>,
  Pointer<_Dados>,
  Pointer<Void>,
  Pointer<Void>,
  Uint32,
  Pointer<_Dados>,
);
typedef _Proteger = int Function(
  Pointer<_Dados>,
  Pointer<Utf16>,
  Pointer<_Dados>,
  Pointer<Void>,
  Pointer<Void>,
  int,
  Pointer<_Dados>,
);
typedef _DesprotegerNativo = Int32 Function(
  Pointer<_Dados>,
  Pointer<Pointer<Utf16>>,
  Pointer<_Dados>,
  Pointer<Void>,
  Pointer<Void>,
  Uint32,
  Pointer<_Dados>,
);
typedef _Desproteger = int Function(
  Pointer<_Dados>,
  Pointer<Pointer<Utf16>>,
  Pointer<_Dados>,
  Pointer<Void>,
  Pointer<Void>,
  int,
  Pointer<_Dados>,
);

/// O MSTSC lê o .rdp em UTF-16 e a senha protegida para o usuário local.
Uint8List configuracaoWts(String endereco, String usuario, String senha) {
  final texto = [
    'full address:s:$endereco',
    'username:s:$usuario',
    'prompt for credentials:i:${senha.isEmpty ? 1 : 0}',
    if (senha.isNotEmpty) 'password 51:b:${_protegerSenhaWts(senha)}',
    '',
  ].join('\r\n');
  final unidades = [0xfeff, ...texto.codeUnits];
  final dados = ByteData(unidades.length * 2);
  for (var i = 0; i < unidades.length; i++) {
    dados.setUint16(i * 2, unidades[i], Endian.little);
  }
  return dados.buffer.asUint8List();
}

String _protegerSenhaWts(String senha) {
  try {
    return protegerCredencial(senha);
  } on ErroNucleo {
    throw ErroNucleo(
      'SenhaWtsIndisponivel',
      'O Windows não conseguiu preparar a senha para o WTS.',
    );
  }
}

final _liberar = DynamicLibrary.open('kernel32.dll')
    .lookupFunction<
      Pointer<Void> Function(Pointer<Void>),
      Pointer<Void> Function(Pointer<Void>)
    >('LocalFree');
const _semInterface = 0x01; // CRYPTPROTECT_UI_FORBIDDEN

String protegerCredencial(String senha) {
  final proteger = DynamicLibrary.open('crypt32.dll')
      .lookupFunction<_ProtegerNativo, _Proteger>('CryptProtectData');
  return using((arena) {
    final texto = senha.toNativeUtf16(allocator: arena).cast<Uint8>();
    final entrada = arena<_Dados>();
    final saida = arena<_Dados>();
    entrada.ref
      ..tamanho = (senha.length + 1) * 2
      ..bytes = texto;
    try {
      if (proteger(
            entrada,
            nullptr,
            nullptr,
            nullptr,
            nullptr,
            _semInterface,
            saida,
          ) ==
          0) {
        throw ErroNucleo(
          'CredencialIndisponivel',
          'O Windows não conseguiu proteger a credencial.',
        );
      }
      return saida.ref.bytes
          .asTypedList(saida.ref.tamanho)
          .map((byte) => byte.toRadixString(16).padLeft(2, '0'))
          .join();
    } finally {
      texto
          .asTypedList(entrada.ref.tamanho)
          .fillRange(0, entrada.ref.tamanho, 0);
      if (saida.ref.bytes != nullptr) _liberar(saida.ref.bytes.cast());
    }
  });
}

String? desprotegerCredencial(String protegido) {
  final desproteger = DynamicLibrary.open('crypt32.dll')
      .lookupFunction<_DesprotegerNativo, _Desproteger>('CryptUnprotectData');
  return using((arena) {
    final entrada = arena<_Dados>();
    final saida = arena<_Dados>();
    final tamanho = protegido.length ~/ 2;
    if (tamanho == 0 || protegido.length.isOdd) return null;
    final bytes = arena<Uint8>(tamanho);
    final buffer = bytes.asTypedList(tamanho);
    for (var i = 0; i < tamanho; i++) {
      final byte = int.tryParse(
        protegido.substring(i * 2, i * 2 + 2),
        radix: 16,
      );
      if (byte == null) return null;
      buffer[i] = byte;
    }
    entrada.ref
      ..tamanho = tamanho
      ..bytes = bytes;
    try {
      if (desproteger(
                entrada,
                nullptr,
                nullptr,
                nullptr,
                nullptr,
                _semInterface,
                saida,
              ) ==
              0 ||
          saida.ref.tamanho < 2 ||
          saida.ref.tamanho.isOdd) {
        return null;
      }
      return saida.ref.bytes.cast<Utf16>().toDartString(
        length: saida.ref.tamanho ~/ 2 - 1,
      );
    } finally {
      if (saida.ref.bytes != nullptr) {
        saida.ref.bytes
            .asTypedList(saida.ref.tamanho)
            .fillRange(0, saida.ref.tamanho, 0);
        _liberar(saida.ref.bytes.cast());
      }
    }
  });
}
