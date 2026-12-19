// The app's storage on a device: run with `flutter test integration_test -d <device>`. It proves the tokens reach the
// platform's secure storage (the Keychain on iOS, the Keystore-backed storage on Android) and come back, and that
// the support directory takes the app's JSON files. Every value is invented.
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/auth/session_store.dart';
import 'package:pulse/storage/json_store.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('the session survives a round trip through secure storage', (
    tester,
  ) async {
    final store = SecureSessionStore();
    final session = StoredSession(
      server: Uri.parse('https://pulse.example.com'),
      session: Session(
        tokenType: 'Bearer',
        accessToken: 'access-test',
        accessExpiresAt: DateTime.utc(2026, 3, 2, 6, 30),
        refreshToken: 'refresh-test',
        refreshExpiresAt: DateTime.utc(2026, 5, 1, 6, 15),
        deviceId: 'dev-test',
        account: Account(
          id: 'acct-test',
          email: 'runner@example.com',
          isAdmin: false,
          createdAt: DateTime.utc(2026, 1, 5, 8),
        ),
      ),
    );

    await store.write(session);
    final read = await store.read();
    expect(read!.session.refreshToken, 'refresh-test');
    expect(read.server, Uri.parse('https://pulse.example.com'));

    await store.write(null);
    expect(await store.read(), isNull);
  });

  testWidgets('the support directory keeps JSON files', (tester) async {
    final store = FileJsonStore(getApplicationSupportDirectory);
    await store.write('integration_test', {'ok': true});
    expect(await store.read('integration_test'), {'ok': true});
    await store.write('integration_test', null);
    expect(await store.read('integration_test'), isNull);
  });
}
