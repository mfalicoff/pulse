import 'package:pulse/time_zone.dart';

/// A phone whose time zone is [name] (invented; null for one the platform can't give and no fallback).
class FixedTimeZone extends AppTimeZone {
  const FixedTimeZone(this.name);

  final String? name;

  @override
  Future<String?> at(DateTime now) async => name;
}
