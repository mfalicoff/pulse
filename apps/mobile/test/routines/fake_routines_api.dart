// An in-memory pulse-api for the routines screens: routines and exercises, with the contract's status codes.
// Every value is invented.
import 'dart:convert';

import 'package:pulse/api/api_client.dart';

class FakeRoutinesTransport implements ApiTransport {
  FakeRoutinesTransport({List<Routine>? routines, List<Exercise>? exercises})
    : routines = [...?routines],
      exercises = [...?exercises];

  final List<Routine> routines;
  final List<Exercise> exercises;
  final requests = <ApiRequest>[];

  /// The routine the list says is next.
  String? nextRoutineId;

  /// When set, every request fails as if the network were down.
  bool offline = false;
  var _next = 0;

  @override
  Future<ApiResponse> send(ApiRequest request) async {
    if (offline) throw const NetworkException('offline');
    requests.add(request);
    final body = request.body as Map<String, dynamic>?;
    final parts = request.path.split('/'); // '', api, v1, routines, id
    final id = parts.length > 4 ? Uri.decodeComponent(parts[4]) : null;
    switch ((request.method, parts[3], id)) {
      case ('GET', 'routines', null):
        return _json(
          200,
          RoutineList(
            routines: routines,
            nextRoutineId: nextRoutineId,
          ).toJson(),
        );
      case ('POST', 'routines', null):
        final r = RoutineRequest.fromJson(body!);
        if (_nameTaken(r.name, null)) return _error(409, 'routine_name_taken');
        final routine = _routine('r-${_next++}', r, null);
        routines.add(routine);
        return _json(201, routine.toJson());
      case ('GET', 'routines', final id?):
        final r = routines.where((r) => r.id == id).firstOrNull;
        return r == null ? _error(404, 'not_found') : _json(200, r.toJson());
      case ('PUT', 'routines', final id?):
        final i = routines.indexWhere((r) => r.id == id);
        if (i < 0) return _error(404, 'not_found');
        final r = RoutineRequest.fromJson(body!);
        if (_nameTaken(r.name, id)) return _error(409, 'routine_name_taken');
        routines[i] = _routine(id, r, routines[i]);
        return _json(200, routines[i].toJson());
      case ('DELETE', 'routines', final id?):
        _leaveRotation(id);
        routines.removeWhere((r) => r.id == id);
        return ApiResponse(204, '');
      case ('GET', 'exercises', null):
        return _json(200, ExerciseList(exercises: exercises).toJson());
      case ('POST', 'exercises', null):
        final e = _exercise('x-${_next++}', ExerciseRequest.fromJson(body!));
        exercises.add(e);
        return _json(201, e.toJson());
      case ('PUT', 'exercises', final id?):
        final i = exercises.indexWhere(
          (e) => e.id == id && e.source == ExerciseSource.custom,
        );
        if (i < 0) return _error(404, 'not_found');
        exercises[i] = _exercise(id, ExerciseRequest.fromJson(body!));
        return _json(200, exercises[i].toJson());
    }
    return _error(404, 'not_found');
  }

  bool _nameTaken(String name, String? except) => routines.any(
    (r) => r.id != except && r.name.toLowerCase() == name.toLowerCase(),
  );

  Exercise? _resolve(RoutineExerciseRequest e) {
    if (e.exerciseId case final id?) {
      return exercises.where((x) => x.id == id).firstOrNull;
    }
    return exercises
        .where((x) => x.name.toLowerCase() == e.name.toLowerCase())
        .firstOrNull;
  }

  /// Takes the routine [id] out of the rotation, closing the gap, as the server does.
  void _leaveRotation(String id) {
    final at = routines.where((r) => r.id == id).firstOrNull?.rotationPosition;
    if (at == null) return;
    for (final (i, r) in routines.indexed) {
      final p = r.rotationPosition;
      if (p == null) continue;
      routines[i] = _withPosition(r, r.id == id ? null : (p > at ? p - 1 : p));
    }
  }

  static Routine _withPosition(Routine r, int? position) => Routine(
    id: r.id,
    name: r.name,
    usualMinutes: r.usualMinutes,
    rotationPosition: position,
    lastDoneOn: r.lastDoneOn,
    exercises: r.exercises,
    createdAt: r.createdAt,
    updatedAt: r.updatedAt,
  );

  /// The rotation place a routine gets from [r]: last when put in, none when taken out, else as it was.
  int? _place(String id, RoutineRequest r, Routine? before) {
    final current = before?.rotationPosition;
    switch (r.inRotation) {
      case true when current == null:
        final taken = [for (final x in routines) ?x.rotationPosition];
        return taken.fold<int>(0, (a, b) => a > b ? a : b) + 1;
      case false when current != null:
        _leaveRotation(id);
        return null;
      default:
        return current;
    }
  }

  Routine _routine(String id, RoutineRequest r, Routine? before) => Routine(
    id: id,
    name: r.name,
    usualMinutes: r.usualMinutes,
    rotationPosition: _place(id, r, before),
    lastDoneOn: before?.lastDoneOn,
    exercises: [
      for (final e in r.exercises)
        if (_resolve(e) case final x)
          RoutineExercise(
            name: e.name,
            mapped: x != null,
            exerciseId: x?.id,
            sets: e.sets,
            repsMin: e.repsMin,
            repsMax: e.repsMax ?? e.repsMin,
            rir: e.rir,
            muscles: x?.muscles ?? const [],
          ),
    ],
    createdAt: DateTime.utc(2026, 12, 1),
    updatedAt: DateTime.utc(2026, 12, 1),
  );

  Exercise _exercise(String id, ExerciseRequest r) {
    final same = exercises.where((x) => x.id == r.sameAs).firstOrNull;
    return Exercise(
      id: id,
      name: r.name,
      source: ExerciseSource.custom,
      sameAs: r.sameAs,
      modifier: same?.modifier ?? r.modifier ?? ExerciseModifier.standard,
      muscles:
          same?.muscles ??
          [
            for (final m in r.muscles ?? const <MuscleRequest>[])
              MuscleLoad(
                muscle: m.muscle,
                role: m.role,
                weight: switch (m.role) {
                  MuscleRole.primary => 1,
                  MuscleRole.secondary => 0.5,
                  MuscleRole.stabiliser => 0.25,
                },
              ),
          ],
    );
  }

  static ApiResponse _json(int status, Object body) =>
      ApiResponse(status, jsonEncode(body));

  static ApiResponse _error(int status, String code) =>
      _json(status, {'code': code, 'message': code, 'request_id': 'req-test'});
}
