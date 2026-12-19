import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/auth/server_address.dart';

void main() {
  test('normalises what people type', () {
    for (final (input, expected) in [
      ('pulse.example.com', 'https://pulse.example.com'),
      ('  Pulse.Example.COM/  ', 'https://pulse.example.com'),
      ('https://pulse.example.com:443/', 'https://pulse.example.com'),
      ('https://pulse.example.com:8443', 'https://pulse.example.com:8443'),
      ('http://192.168.1.20:8080', 'http://192.168.1.20:8080'),
      ('HTTPS://example.com/pulse//', 'https://example.com/pulse'),
    ]) {
      expect(parseServerAddress(input).toString(), expected, reason: input);
    }
  });

  test('refuses what cannot be a server address', () {
    for (final (input, problem) in [
      ('', ServerAddressProblem.empty),
      ('   ', ServerAddressProblem.empty),
      ('ftp://pulse.example.com', ServerAddressProblem.unsupportedScheme),
      ('https://', ServerAddressProblem.invalid),
      ('https://pulse.example.com/?a=1', ServerAddressProblem.extraParts),
      ('https://pulse.example.com/#x', ServerAddressProblem.extraParts),
      ('https://someone@pulse.example.com', ServerAddressProblem.extraParts),
    ]) {
      expect(
        () => parseServerAddress(input),
        throwsA(
          isA<ServerAddressException>().having(
            (e) => e.problem,
            'problem',
            problem,
          ),
        ),
        reason: input,
      );
    }
  });
}
