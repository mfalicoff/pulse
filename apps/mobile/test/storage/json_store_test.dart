import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:pulse/storage/json_store.dart';

void main() {
  late Directory dir;
  late FileJsonStore store;

  setUp(() async {
    dir = await Directory.systemTemp.createTemp('pulse_store');
    store = FileJsonStore(() async => Directory('${dir.path}/support'));
  });
  tearDown(() => dir.delete(recursive: true));

  test('writes, reads and deletes', () async {
    expect(await store.read('server'), isNull);
    await store.write('server', {'a': 1});
    expect(await store.read('server'), {'a': 1});
    expect(
      Directory('${dir.path}/support')
          .listSync()
          .map((f) => f.uri.pathSegments.last),
      ['server.json'],
    );
    await store.write('server', null);
    expect(await store.read('server'), isNull);
  });

  test('a damaged file reads as empty', () async {
    await store.write('server', 'x');
    File('${dir.path}/support/server.json').writeAsStringSync('{not json');
    expect(await store.read('server'), isNull);
  });

  test('keys are plain file names', () {
    expect(() => store.read('../escape'), throwsArgumentError);
  });
}
