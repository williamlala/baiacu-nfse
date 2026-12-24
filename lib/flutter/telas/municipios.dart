/// Municípios do IBGE: o índice em memória, a pesquisa pelo nome e o campo de código do município,
/// que mostra "4316808 - Santa Cruz do Sul/RS". É o mesmo campo no cadastro do serviço, no Emitir e
/// no cadastro do prestador.
library;

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../escala.dart' show quandoOcioso;
import '../kit/flet.dart';
import '../kit/formatos.dart';

/// (nome para a busca, código do IBGE, nome, UF).
typedef Municipio = (String, String, String, String);

List<Municipio>? _municipios;
Map<String, (String, String)>? _porCodigo;

/// Avisa os campos já abertos quando o índice fica pronto (eles mostram só o código até lá).
final _prontos = ValueNotifier<bool>(false);

Municipio _municipio(Object? m) => (
  termosBusca((m as List)[1] as String).join(' '),
  m[0] as String,
  m[1] as String,
  m[2] as String,
);

void _guardar(List<Municipio> lista) {
  _municipios = lista;
  _prontos.value = true;
}

List<Municipio> municipiosBusca() {
  if (_municipios == null) {
    _guardar([for (final m in ja<List>('consulta.municipios')) _municipio(m)]);
  }
  return _municipios!;
}

/// código do IBGE -> (nome, UF), montado uma vez.
Map<String, (String, String)> municipiosPorCodigo() =>
    _porCodigo ??= {for (final m in municipiosBusca()) m.$2: (m.$3, m.$4)};

bool _pedidos = false;

/// Deixa o índice de municípios pronto antes de alguém abrir um cadastro: a lista é lida
/// pelo núcleo fora da thread da tela e o índice é montado aos poucos, com a tela parada.
/// (Sem isto, o primeiro cadastro aberto na sessão esperava a leitura inteira.)
void aquecerMunicipios() {
  if (_municipios != null || _pedidos) return;
  _pedidos = true;
  () async {
    final List<Object?> bruto;
    try {
      bruto = await chamar<List>('consulta.municipios');
    } catch (_) {
      _pedidos = false; // quem precisar lê na hora, como sempre
      return;
    }
    final saida = <Municipio>[];
    var i = 0;
    quandoOcioso(() {
      if (_municipios != null) return false; // alguém precisou antes e já leu
      final relogio = Stopwatch()..start();
      while (i < bruto.length && relogio.elapsedMicroseconds < 2500) {
        saida.add(_municipio(bruto[i++]));
      }
      if (i < bruto.length) return true;
      _guardar(saida);
      return false;
    });
  }();
}

/// Os municípios que casam com o que foi digitado, do mais parecido para o menos: pelo código
/// ("4316") ou pelo nome, com ou sem a UF ("santa cruz", "santa cruz rs").
List<Municipio> pesquisarMunicipios(String texto, {int limite = 40}) {
  final termos = termosBusca(texto);
  if (termos.isEmpty) return const [];
  final lista = municipiosBusca();
  final termo = termos.join(' ');
  if (RegExp(r'^\d+$').hasMatch(termo)) {
    return lista.where((m) => m.$2.startsWith(termo)).take(limite).toList();
  }
  final grupos = List.generate(4, (_) => <Municipio>[]);
  for (final m in lista) {
    final nome = m.$1;
    final grupo = nome == termo
        ? 0
        : nome.startsWith(termo)
        ? 1
        : nome.contains(termo)
        ? 2
        : termos.every('$nome ${m.$4.toLowerCase()}'.contains)
        ? 3
        : -1;
    if (grupo >= 0) grupos[grupo].add(m);
  }
  return [for (final g in grupos) ...g].take(limite).toList();
}

Opcao _opcao(Municipio m) => Opcao(m.$2, '${m.$2} - ${m.$3}/${m.$4}');

/// O código como o campo mostra. Sem o índice pronto, só o código (o nome entra em seguida).
Opcao _opcaoDoCodigo(String codigo) {
  if (_municipios == null) return Opcao(codigo, codigo);
  final m = municipiosPorCodigo()[codigo];
  return m == null
      ? Opcao(codigo, '$codigo - Fora da lista atual', legado: true)
      : Opcao(codigo, '$codigo - ${m.$1}/${m.$2}');
}

/// Código do município com o nome da cidade ao lado. A pessoa digita o nome (ou o código) e
/// escolhe; [codigo] guarda só os 7 dígitos, como vai para a nota.
class CampoMunicipio extends StatefulWidget {
  const CampoMunicipio({
    super.key,
    required this.codigo,
    required this.rotulo,
    required this.tamanho,
    this.desabilitado = false,
    this.compacto = false,
    this.dicaMouse,
    this.aoMudar,
  });

  final TextEditingController codigo;
  final String rotulo;
  final Tamanho tamanho;
  final bool desabilitado;

  /// Campo denso e de letra menor, como os do "Mais campos" do Emitir.
  final bool compacto;
  final String? dicaMouse;
  final ValueChanged<String>? aoMudar;

  @override
  State<CampoMunicipio> createState() => _CampoMunicipioState();
}

class _CampoMunicipioState extends State<CampoMunicipio> {
  final _s = Suspensa();

  @override
  void initState() {
    super.initState();
    _mostrar();
    widget.codigo.addListener(_codigoMudou);
    _prontos.addListener(_indicePronto);
    aquecerMunicipios();
  }

  @override
  void didUpdateWidget(covariant CampoMunicipio antigo) {
    super.didUpdateWidget(antigo);
    if (antigo.codigo != widget.codigo) {
      antigo.codigo.removeListener(_codigoMudou);
      widget.codigo.addListener(_codigoMudou);
      _mostrar();
    }
  }

  @override
  void dispose() {
    widget.codigo.removeListener(_codigoMudou);
    _prontos.removeListener(_indicePronto);
    _s.dispose();
    super.dispose();
  }

  void _mostrar() {
    final codigo = widget.codigo.text.trim();
    _s.opcoes = [if (codigo.isNotEmpty) _opcaoDoCodigo(codigo)];
    _s.por(codigo);
  }

  /// O código mudou por fora (serviço carregado, busca de CEP, o outro campo do mesmo imóvel).
  void _codigoMudou() {
    if (!mounted || widget.codigo.text.trim() == (_s.valor ?? '')) return;
    _mostrar();
    _s.avisar();
  }

  void _indicePronto() {
    if (!mounted || _s.foco.hasFocus) return;
    _mostrar();
    _s.avisar();
  }

  List<Opcao> _pesquisar(String texto) {
    if (texto.trim().isEmpty) {
      return [
        const Opcao('-', 'Digite o nome da cidade', desabilitada: true),
        if (widget.codigo.text.trim().isNotEmpty) const Opcao('', 'Deixar em branco'),
      ];
    }
    final achados = pesquisarMunicipios(texto);
    return achados.isEmpty
        ? const [Opcao('-', 'Nenhuma cidade encontrada', desabilitada: true)]
        : [for (final m in achados) _opcao(m)];
  }

  void _escolher(String? codigo) {
    final novo = codigo ?? '';
    _s.opcoes = [if (novo.isNotEmpty) _opcaoDoCodigo(novo)];
    _s.por(novo);
    _s.avisar();
    if (widget.codigo.text == novo) return;
    widget.codigo.text = novo;
    widget.aoMudar?.call(novo);
  }

  /// Código inteiro digitado e o campo deixado sem escolher na lista: vale como escolhido.
  void _aoDesfocar() {
    final digitado = (_s.texto ?? '').trim();
    if (digitado.length == 7 && municipiosPorCodigo().containsKey(digitado)) {
      _escolher(digitado);
    }
  }

  @override
  Widget build(BuildContext context) {
    // Nome comprido demais para o campo: aparece inteiro na dica.
    final texto = _s.textoDe(_s.valor);
    _s.dica = widget.dicaMouse ?? (texto.length > 36 ? texto : null);
    return ListaSuspensa(
      estado: _s,
      rotulo: widget.rotulo,
      largura: widget.tamanho.largura!,
      altura: widget.tamanho.altura,
      editavel: true,
      filtrar: true,
      substituirAoFocar: true,
      pesquisar: _pesquisar,
      desabilitado: widget.desabilitado,
      tamanhoTexto: widget.compacto ? Letra.campo : null,
      estiloRotulo: widget.compacto ? const TextStyle(fontSize: Letra.texto) : null,
      denso: widget.compacto,
      aoSelecionar: _escolher,
      aoDesfocar: _aoDesfocar,
      idLayout: widget.tamanho.id,
    );
  }
}
