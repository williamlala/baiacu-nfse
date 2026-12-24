/// Ponte da tela com o núcleo no navegador. O que o núcleo em WebAssembly sabe (nucleo_wasm.dart,
/// a parte pura do mesmo núcleo do Windows) responde na hora; o resto vai ao Baiacu NFS-e Server
/// pela conexão da página, como no Modo Cliente. O painel do servidor no navegador também usa
/// este arquivo, sem conexão do Modo Cliente.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:js_interop';

import 'package:web/web.dart' as web;

import 'acesso/nucleo_servidor.dart';
import 'canal_nucleo.dart';
import 'nucleo_wasm.dart';
import 'trilha.dart';

export 'canal_nucleo.dart' show ErroNucleo, SemEmbrulho, desembrulhar;

class Nucleo {
  Nucleo._();

  /// O Baiacu pelo navegador liga ao entrar; o painel do servidor deixa desligado.
  static bool modoCliente = false;
  static NucleoServidor? servidor;

  /// Base do servidor em que se entrou (a mesma do programa no Windows).
  static String? baseServidor;

  /// O que ele oferece além do que os servidores até a 1.1.1.2 tinham (`recursos` da identidade): a tela
  /// esconde o que ele não diz que tem.
  static Set<String> recursosServidor = const {};

  /// No navegador não há núcleo local para iniciar.
  static void iniciar(String raiz) =>
      throw indisponivelNoNavegador('O núcleo deste computador');

  static void encerrar() {}

  static Future<T> chamar<T>(
    String metodo, [
    Map<String, Object?> args = const {},
  ]) => chamarAcompanhando<T>(metodo, args);

  /// Valores fixos que, no Modo Cliente do Windows, o núcleo do computador responde na hora
  /// (`ja`) e o núcleo do navegador não tem: a página lê do servidor uma vez, ao entrar.
  static const _fixos = [
    'ajuda.info',
    'cadastro.servico_padrao',
    'consulta.municipios',
    'doacao.info',
    'emissao.canc_motivos',
    'emissao.subst_motivos',
  ];
  static final _lidos = <String, Object?>{};

  /// Lê os [_fixos] do servidor (em paralelo). Quem falhar fica de fora: a tela que precisar dele
  /// mostra o aviso de operação indisponível, como antes.
  static Future<void> lerFixos() async {
    final canal = servidor;
    if (canal == null) return;
    await Future.wait([
      for (final metodo in _fixos)
        canal.rpc<Object?>(metodo, const {}).then(
          (v) => _lidos[metodo] = metodo == 'ajuda.info' ? _ajuda(v) : v,
          onError: (Object e) {
            web.console.warn('Baiacu: "$metodo" não foi lido do servidor: $e'.toJS);
            return null;
          },
        ),
    ]);
  }

  /// A ajuda do servidor (e-mail de suporte, versão), com o manual publicado no lugar do arquivo
  /// que fica no computador do servidor.
  static Map<String, Object?> _ajuda(Object? v) => {
    ...(v as Map).cast<String, Object?>(),
    'manual':
        '${(v)['pagina_projeto'] ?? 'https://github.com/williamlala/baiacu-nfse'}/blob/main/docs/Manual-Baiacu-NFS-e.pdf',
    'manual_existe': true,
  };

  /// Ao sair do servidor: os valores lidos são do servidor em que se entrou.
  static void esquecerFixos() => _lidos.clear();

  static Future<T> chamarAcompanhando<T>(
    String metodo,
    Map<String, Object?> args, {
    void Function(Object?)? aoAvisar,
  }) {
    final local = _local(metodo, args) ?? _lidos[metodo];
    if (local != null) return Future.value(local as T);
    final canal = servidor;
    final resposta = NucleoWasm.atende(metodo)
        ? Future<T>.sync(() => NucleoWasm.chamar(metodo, args) as T)
        : canal == null
        ? Future<T>.error(
            ErroNucleo(
              'ServidorDesconectado',
              'A conexão com o servidor foi encerrada.',
            ),
          )
        : Future<T>.sync(
            () => canal.rpc<T>(metodo, args, aoAvisar: aoAvisar),
          ).catchError(
            // O que no Windows roda no núcleo do próprio computador e o núcleo do navegador
            // ainda não tem, o servidor recusa.
            (Object _) {
              // Para quem mantém o programa: qual operação faltou (no console do navegador).
              web.console.warn('Baiacu: "$metodo" ainda não roda no navegador.'.toJS);
              throw indisponivelNoNavegador('Esta operação');
            },
            test: (erro) =>
                erro is ErroNucleo && erro.tipo == 'OperacaoIndisponivel',
          );
    // A resposta costuma mudar a tela: a trilha lê de novo o que está à vista.
    if (!Trilha.instalada || metodo.startsWith('registro.')) return resposta;
    return resposta.whenComplete(Trilha.agendar);
  }

  /// O que, no Modo Cliente do Windows, cada computador guarda ou faz para si. No navegador:
  /// a aparência fica guardada pelo navegador para este endereço; o preparo do PDF, da emissão e
  /// do e-mail e a limpeza de temporários não têm o que fazer (tudo isso acontece no servidor).
  static Object? _local(String metodo, Map<String, Object?> args) => switch (metodo) {
    'aparencia.carregar' => _aparencia(),
    'aparencia.salvar' => _salvarAparencia(args),
    'pdf.aquecer_danfse' ||
    'emissao.aquecer' ||
    'cofre.limpar_temporarios' ||
    'correio.encerrar_smtp' => _semEfeito,
    _ => null,
  };

  static const _semEfeito = <String, Object?>{};
  static const _chaveAparencia = 'baiacu.aparencia';

  /// A de fábrica (a do núcleo, `aparencia::PADRAO`) ou a que este navegador guardou, conferida
  /// pelo núcleo como no Windows.
  static Map<String, String> _aparencia() {
    const padrao = {'fundo': '#F8F4FF', 'cartoes': '#F1ECFA'};
    try {
      final salvo = web.window.localStorage.getItem(_chaveAparencia);
      if (salvo == null || salvo.isEmpty) return padrao;
      final cores = (jsonDecode(salvo) as Map).cast<String, Object?>();
      return {
        for (final nome in const ['fundo', 'cartoes'])
          nome: NucleoWasm.chamar('aparencia.validar', {
            'cor': cores[nome] ?? padrao[nome],
          }) as String,
      };
    } catch (_) {
      return padrao;
    }
  }

  static Map<String, String> _salvarAparencia(Map<String, Object?> args) {
    final cores = {
      for (final nome in const ['fundo', 'cartoes'])
        nome: NucleoWasm.chamar('aparencia.validar', {'cor': args[nome]}) as String,
    };
    try {
      web.window.localStorage.setItem(_chaveAparencia, jsonEncode(cores));
    } catch (_) {
      throw ErroNucleo(
        'PreferenciaNaoGravada',
        'O navegador não deixou guardar as cores.',
      );
    }
    return cores;
  }

  /// O que o núcleo do navegador sabe responde na hora (como no Windows); o resto vai ao
  /// servidor e chega como Future.
  static FutureOr<T> agora<T>(
    String metodo, [
    Map<String, Object?> args = const {},
  ]) {
    if (NucleoWasm.atende(metodo)) return NucleoWasm.chamar(metodo, args) as T;
    final local = _local(metodo, args) ?? _lidos[metodo];
    if (local != null) return local as T;
    return chamar<T>(metodo, args);
  }

  /// No navegador não existe espera síncrona: quem precisa do valor usa [agora] ou [chamar].
  static T ja<T>(String metodo, [Map<String, Object?> args = const {}]) {
    if (NucleoWasm.atende(metodo)) return NucleoWasm.chamar(metodo, args) as T;
    final local = _local(metodo, args) ?? _lidos[metodo];
    if (local != null) return local as T;
    web.console.warn('Baiacu: "$metodo" pediu resposta na hora (ja), que o navegador não tem.'.toJS);
    throw indisponivelNoNavegador('Esta operação');
  }
}

/// Preferências de tela (animação do login e afins): no navegador, guardadas por ele para este
/// endereço, nunca no banco do servidor.
abstract final class Preferencias {
  static const _prefixo = 'baiacu.preferencia.';

  static Future<String> ler(String chave, {String prestador = ''}) async =>
      lerJa(chave);

  static String lerJa(String chave, {String prestador = ''}) {
    try {
      return web.window.localStorage.getItem('$_prefixo$chave') ?? '';
    } catch (_) {
      // Navegador que não guarda nada (janela privativa com bloqueio): o padrão.
      return '';
    }
  }

  static void gravarJa(String chave, String valor, {String prestador = ''}) {
    try {
      web.window.localStorage.setItem('$_prefixo$chave', valor);
    } catch (_) {
      throw ErroNucleo(
        'PreferenciaNaoGravada',
        'O navegador não deixou guardar esta preferência.',
      );
    }
  }
}
