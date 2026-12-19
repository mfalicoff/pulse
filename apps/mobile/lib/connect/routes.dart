/// The Connect data route.
abstract final class ConnectRoutes {
  /// Connect data: the sources, the phone's health permissions and calibration.
  static const connect = '/connect';

  /// Connect data with every health permission's explanation open, as Health Connect's "why does Pulse read
  /// this" links open it.
  static const explain = '/connect?explain=true';
}
