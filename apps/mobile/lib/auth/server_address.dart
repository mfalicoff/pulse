/// Reads the server address a person types: `pulse.example.com`, `https://pulse.example.com/`, or a reverse proxy's
/// path such as `https://example.com/pulse`.
library;

/// Why an address was refused. The sign-in screen words each one for people.
enum ServerAddressProblem {
  /// Nothing was entered.
  empty,

  /// Not an address at all, or no host.
  invalid,

  /// A scheme other than `https` or `http`.
  unsupportedScheme,

  /// A query string, fragment or user info, which the app would drop.
  extraParts,
}

class ServerAddressException implements Exception {
  const ServerAddressException(this.problem);

  final ServerAddressProblem problem;

  @override
  String toString() => 'ServerAddressException(${problem.name})';
}

/// Normalises [input] to the server's base address: `https` unless `http` is typed, a lower-case host, no default
/// port, and no trailing slash. Throws [ServerAddressException].
Uri parseServerAddress(String input) {
  var text = input.trim();
  if (text.isEmpty) {
    throw const ServerAddressException(ServerAddressProblem.empty);
  }
  if (!text.contains('://')) text = 'https://$text';
  final Uri uri;
  try {
    uri = Uri.parse(text);
  } on FormatException {
    throw const ServerAddressException(ServerAddressProblem.invalid);
  }
  final scheme = uri.scheme.toLowerCase();
  if (scheme != 'https' && scheme != 'http') {
    throw const ServerAddressException(ServerAddressProblem.unsupportedScheme);
  }
  if (uri.host.isEmpty || uri.host.contains(' ')) {
    throw const ServerAddressException(ServerAddressProblem.invalid);
  }
  if (uri.hasQuery || uri.hasFragment || uri.userInfo.isNotEmpty) {
    throw const ServerAddressException(ServerAddressProblem.extraParts);
  }
  var path = uri.path;
  while (path.endsWith('/')) {
    path = path.substring(0, path.length - 1);
  }
  return Uri(
    scheme: scheme,
    host: uri.host.toLowerCase(),
    port: uri.hasPort ? uri.port : null,
    path: path,
  );
}
