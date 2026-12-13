import 'dart:typed_data';

import '../canal_nucleo.dart';

/// No navegador não há acesso WTS (área de trabalho remota).
Uint8List configuracaoWts(String endereco, String usuario, String senha) =>
    throw indisponivelNoNavegador('O acesso WTS');

/// No navegador não há onde guardar a senha protegida pelo Windows.
String protegerCredencial(String senha) =>
    throw indisponivelNoNavegador('Guardar a senha neste computador');

/// Nada foi guardado pelo navegador: não há o que abrir.
String? desprotegerCredencial(String protegido) => null;
