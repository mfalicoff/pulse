// The workout detail screens' behaviour: how they word and place the server's answers, loading against an in-memory
// server, and opening them from Strain. Every user, workout and value is invented.
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api_client.dart' hide UnitSettings;
import 'package:pulse/auth/auth.dart';
import 'package:pulse/scores/score_routes.dart';
import 'package:pulse/settings/preferences.dart'
    show UnitPair, UnitSettings, UnitSettingsController;
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/train/train_routes.dart';
import 'package:pulse/workouts/endurance_data.dart';
import 'package:pulse/workouts/endurance_view.dart';
import 'package:pulse/workouts/workout_data.dart';
import 'package:pulse/workouts/workout_routes.dart';
import 'package:pulse/workouts/workout_screen.dart';
import 'package:pulse/workouts/workout_view.dart';

/// Saturday 19 December 2026, 9 am, local time.
final _now = DateTime(2026, 12, 19, 9);

const _date = '2026-12-18';

Map<String, dynamic> _workout({
  String id = 'garmin:1',
  String sport = 'strength',
  String typeKey = 'strength_training',
  String? name = 'Pull B',
  double duration = 3124,
  double? distance,
  double? avgHr = 118,
  List<String> sources = const ['garmin', 'health_connect'],
}) => {
  'id': id,
  'sport': sport,
  'type_key': typeKey,
  'name': ?name,
  'local_date': _date,
  // 6:10 pm at UTC−5.
  'start_at': '2026-12-18T23:10:00Z',
  'utc_offset_min': -300,
  'duration_s': duration,
  'distance_m': ?distance,
  'avg_hr_bpm': ?avgHr,
  'max_hr_bpm': avgHr == null ? null : avgHr + 34,
  'energy_kcal': 310,
  'sources': sources,
  'has_streams': true,
};

Map<String, dynamic> _metrics({
  String sport = 'strength',
  List<Map<String, dynamic>> timeInZones = const [],
  List<Map<String, dynamic>> splits = const [],
  int moving = 3124,
}) => {
  'sport': sport,
  'duration_s': 3124,
  'moving_s': moving,
  'power_curve': <Object>[],
  'pace_curve': <Object>[],
  'time_in_zones': timeInZones,
  'zones_missing': <Object>[],
  'splits': splits,
  'split_m': 1000,
  'laps': <Object>[],
  'missing': <Object>[],
};

final _hrZones = {
  'kind': 'heart_rate_other',
  'unit': 'bpm',
  'method': 'lthr',
  'total_s': 3124,
  'zones': [
    {'number': 1, 'high': 145, 'seconds': 1320},
    {'number': 2, 'low': 146, 'high': 154, 'seconds': 1150},
    {'number': 3, 'low': 155, 'high': 162, 'seconds': 520},
    {'number': 4, 'low': 163, 'high': 171, 'seconds': 134},
    {'number': 5, 'low': 172, 'seconds': 0},
  ],
};

final _zones = {
  'kinds': [
    {
      'kind': 'heart_rate_other',
      'unit': 'bpm',
      'method': 'lthr',
      'thresholds': {
        'lthr_bpm': {'value': 171, 'source': 'manual'},
      },
      'missing': <Object>[],
    },
    {
      'kind': 'swim_pace',
      'unit': 's_per_100m',
      'method': 'css',
      'thresholds': {
        'css_s_per_100m': {'value': 112, 'source': 'test'},
      },
      'missing': <Object>[],
    },
  ],
  'suggestions': <Object>[],
  'update_from_garmin': false,
};

Map<String, dynamic> _activity({
  String id = 'garmin:1',
  String sport = 'strength',
  String typeKey = 'strength_training',
  String method = 'effort',
  double tss = 41,
  double strain = 5.2,
}) => {
  'id': id,
  'sport': sport,
  'type_key': typeKey,
  'name': 'Pull B',
  'start_at': '2026-12-18T23:10:00Z',
  'duration_s': 3124,
  'utc_offset_min': -300,
  'sources': ['garmin'],
  'tss': tss,
  'tss_method': method,
  'strain': strain,
};

Map<String, dynamic> _strainDay(List<Map<String, dynamic>> activities) => {
  'date': _date,
  'strain': 9.1,
  'tss': 60,
  'steps_tss': 4,
  'missing': <Object>[],
  'activities': activities,
  'through_day': <Object>[],
  'heart_rate_zones': <Object>[],
  'load': {'fitness': 60, 'fatigue': 64, 'form': -4},
  'history': <Object>[],
};

Map<String, dynamic> _muscle(
  String muscle,
  double readiness,
  String band, {
  String? lastTrained,
  double? lastSets,
  List<double>? range,
}) => {
  'muscle': muscle,
  'readiness': readiness,
  'band': band,
  'estimated': range != null,
  'range': ?(range == null ? null : {'low': range[0], 'high': range[1]}),
  'last_trained': ?lastTrained,
  'last_sets': ?lastSets,
};

final _trainDay = {
  'date': '2026-12-19',
  'at': '2026-12-19T14:00:00Z',
  'muscles': [
    _muscle(
      'lats',
      56,
      'recovering',
      range: [47, 65],
      lastTrained: _date,
      lastSets: 7.6,
    ),
    _muscle(
      'biceps',
      58,
      'recovering',
      range: [49, 67],
      lastTrained: _date,
      lastSets: 5,
    ),
    _muscle('quads', 58.4, 'recovering', lastTrained: _date),
    _muscle('calves', 64, 'trainable', lastTrained: _date),
    _muscle('chest', 95, 'ready'),
  ],
  'weekly_sets': {
    'from': '2026-12-14',
    'to': '2026-12-20',
    'growth_low': 10,
    'growth_high': 20,
    'groups': <Object>[],
  },
  'routines': <Object>[],
  'missing': <Object>[],
  'unmapped': <Object>[],
};

final _exercises = {
  'exercises': [
    {
      'id': 'ex-pullup',
      'name': 'Weighted pull-up',
      'source': 'catalogue',
      'modifier': 'standard',
      'muscles': [
        {'muscle': 'lats', 'role': 'primary', 'weight': 1},
        {'muscle': 'biceps', 'role': 'secondary', 'weight': 0.5},
      ],
    },
    {
      'id': 'ex-curl',
      'name': 'Incline curl',
      'source': 'catalogue',
      'modifier': 'standard',
      'muscles': [
        {'muscle': 'biceps', 'role': 'primary', 'weight': 1},
      ],
    },
  ],
};

Map<String, dynamic> _session({bool routine = true, bool logged = false}) => {
  'id': 'garmin:1',
  'local_date': _date,
  'start_at': '2026-12-18T23:10:00Z',
  'duration_s': 3124,
  'name': 'Pull B',
  'sources': ['garmin', 'health_connect'],
  'routine': ?(routine
      ? {'id': 'r1', 'name': 'Pull B', 'linked_by': 'title'}
      : null),
  'suggestions': <Object>[],
  'estimated': routine && !logged,
  'template': ?(routine && !logged
      ? {
          'scale': 0.95,
          'scaled': true,
          'exercises': [
            {
              'name': 'Weighted pull-up',
              'exercise_id': 'ex-pullup',
              'template_sets': 4,
              'sets': 3.8,
              'reps_min': 6,
              'reps_max': 6,
              'rir': 2,
            },
            {
              'name': 'Incline curl',
              'exercise_id': 'ex-curl',
              'template_sets': 3,
              'sets': 2.85,
              'reps_min': 10,
              'reps_max': 12,
              'rir': 2,
            },
          ],
        }
      : null),
  'logged': ?(logged
      ? {
          'source': 'macrofactor',
          'sets': [
            {
              'exercise': 'Weighted pull-up',
              'exercise_id': 'ex-pullup',
              'warmup': true,
              'weight_kg': 0,
              'reps': 8,
            },
            for (final reps in [6, 6, 5])
              {
                'exercise': 'Weighted pull-up',
                'exercise_id': 'ex-pullup',
                'warmup': false,
                'weight_kg': 20,
                'reps': reps,
                'rir': reps == 5 ? 1 : 2,
              },
            {
              'exercise': 'Incline curl',
              'exercise_id': 'ex-curl',
              'warmup': false,
              'weight_kg': 12,
              'reps': 12,
            },
          ],
        }
      : null),
};

Map<String, dynamic> _streams({bool route = false, bool speed = false}) => {
  'workout_id': 'garmin:1',
  'streams': {
    'sport': 'strength',
    'duration_s': 3124,
    'interval_s': 10,
    'heart_rate_bpm': {
      // A stretch without heart rate between 1000 and 1500 s.
      'time_s': [0, 10, 20, 30, 1500, 1510, 1520],
      'values': [90, 104, 118, 131, 122, 119, 128],
    },
    'altitude_m': {
      'time_s': [0, 1500, 3120],
      'values': [212, 852, 212],
    },
    if (speed)
      'speed_mps': {
        'time_s': [0, 10, 20, 30],
        'values': [0.77, 0.89, 0.85, 0],
      },
  },
  if (route)
    'route': {
      'points': [
        {'time_s': 0, 'latitude_deg': 45.0, 'longitude_deg': 6.0},
        {'time_s': 600, 'latitude_deg': 45.01, 'longitude_deg': 6.02},
        {'time_s': 1200, 'latitude_deg': 45.0, 'longitude_deg': 6.04},
      ],
    },
};

/// What a workout did, with nothing scored.
const Map<String, dynamic> _noEffect = {
  'trimp': {
    'missing': ['heart_rate'],
  },
  'muscle_load': {'muscles': <Object>[], 'missing': <Object>[]},
  'fuel': {
    'missing': ['energy'],
  },
};

WorkoutDetail _detail(
  Map<String, dynamic> workout, [
  Map<String, dynamic>? metrics,
  Map<String, dynamic>? strain,
]) => WorkoutDetail.fromJson({
  'workout': workout,
  'distance_unit': 'km',
  'metrics': ?metrics,
  'recorded': {'ascent_m': 640, 'descent_m': 640},
  'strain': ?strain,
  ..._noEffect,
}, 'test');

/// An invented 8 km run: a route with distances, heart rate, pace and cadence, and kilometre splits.
WorkoutDetail _runDetail() => WorkoutDetail.fromJson({
  'workout': _workout(
    id: 'garmin:2',
    sport: 'run',
    typeKey: 'running',
    name: 'Easy run',
    duration: 2700,
    distance: 8000,
    avgHr: 148,
  ),
  'distance_unit': 'km',
  'metrics': {
    ..._metrics(
      sport: 'run',
      moving: 2700,
      splits: [
        for (var i = 1; i <= 8; i++)
          {
            'number': i,
            'distance_m': 1000,
            'time_s': 330 + i * 2,
            'pace_s': 330 + i * 2,
            'avg_hr_bpm': 140 + i,
          },
      ],
    ),
    'duration_s': 2700,
    'recovery_hr': {'end_bpm': 150, 'drop_60_bpm': 28, 'drop_120_bpm': 44},
  },
  'usual_recovery': {'drop_60_bpm': 25, 'drop_120_bpm': 40, 'workouts': 9},
  'recorded': {'ascent_m': 42, 'descent_m': 40},
  ..._noEffect,
}, 'test');

WorkoutStreams _runStreams() => WorkoutStreams.fromJson({
  'workout_id': 'garmin:2',
  'streams': {
    'sport': 'run',
    'duration_s': 2700,
    'interval_s': 10,
    'heart_rate_bpm': {
      'time_s': [0, 900, 1800, 2700],
      'values': [120, 146, 152, 160],
    },
    'pace_s_per_km': {
      'time_s': [0, 900, 1800, 2700],
      'values': [350, 340, 335, 330],
    },
    'cadence': {
      'time_s': [0, 900, 1800, 2700],
      'values': [168, 172, 174, 176],
    },
    'altitude_m': {
      'time_s': [0, 900, 1800, 2700],
      'values': [20, 34, 41, 22],
    },
  },
  'route': {
    'points': [
      for (var i = 0; i <= 16; i++)
        {
          'time_s': i * 168,
          'latitude_deg': 10.0 + i * 0.003,
          'longitude_deg': 20.0 + (i.isEven ? 0.0 : 0.002),
          'distance_m': i * 500,
          'altitude_m': 20 + i,
          'heart_rate_zone': 1 + i % 4,
          'pace_zone': 1 + i % 3,
        },
    ],
  },
}, 'test');

/// An invented indoor ride on a trainer: power, heart rate and a power curve, with FTP 240 W.
WorkoutDetail _rideDetail() => WorkoutDetail.fromJson({
  'workout': {
    ..._workout(
      id: 'garmin:3',
      sport: 'bike',
      typeKey: 'indoor_cycling',
      name: null,
      duration: 3600,
      avgHr: 140,
    ),
    'avg_power_w': 180,
  },
  'distance_unit': 'km',
  'metrics': {
    ..._metrics(sport: 'bike', moving: 3600),
    'duration_s': 3600,
    'avg_power_w': 180,
    'normalized_power_w': 196,
    'intensity_factor': 0.82,
    'variability_index': 1.09,
    'power_curve': [
      for (final (d, w) in [(5, 520), (60, 330), (300, 260), (1200, 215)])
        {'duration_s': d, 'watts': w},
    ],
  },
  ..._noEffect,
}, 'test');

WorkoutStreams _rideStreams() => WorkoutStreams.fromJson({
  'workout_id': 'garmin:3',
  'streams': {
    'sport': 'bike',
    'duration_s': 3600,
    'interval_s': 10,
    'power_w': {
      'time_s': [for (var t = 0; t < 3600; t += 60) t],
      'values': [for (var t = 0; t < 3600; t += 60) 150 + (t ~/ 60) % 5 * 15],
    },
    'heart_rate_bpm': {
      'time_s': [0, 1800, 3590],
      'values': [110, 140, 152],
    },
  },
}, 'test');

final _rideZones = Zones.fromJson({
  'kinds': [
    {
      'kind': 'power',
      'unit': 'w',
      'method': 'coggan',
      'thresholds': {
        'ftp_w': {'value': 240, 'source': 'manual'},
      },
      'missing': <Object>[],
    },
  ],
  'suggestions': <Object>[],
  'update_from_garmin': false,
}, 'test');

void main() {
  group('wording', () {
    test('times, paces and the day', () {
      expect(stopwatch(3124), '52:04');
      expect(stopwatch(5652), '1:34:12');
      expect(paceClock(861), '14:21');
      expect(durationTile(13320).value, '3:42');
      expect(durationTile(13320).label, 'hours');
      expect(durationTile(2700).label, 'duration');
      final w = Workout.fromJson(_workout(), 'test');
      expect(workoutMeta(w, range: true), 'Friday 18 Dec · 6:10–7:02 pm');
      expect(workoutMeta(w), 'Friday 18 Dec · 6:10 pm');
      expect(typeWords('indoor_climbing'), 'Indoor climbing');
      expect(
        sourcesLine(['garmin', 'health_connect', 'garmin']),
        'Garmin · Health Connect',
      );
    });

    test('a chart scale has a tick a step in from each end', () {
      final s = chartScale(90, 132, 20);
      expect((s.min, s.max), (80.0, 160.0));
      expect(s.ticks, [100, 140]);
    });

    test('logged sets in one line', () {
      final sets = [
        for (final (reps, rir) in [(6, 2), (6, 2), (5, 1)])
          StrengthLoggedSet(
            exercise: 'Row',
            warmup: false,
            weightKg: 32,
            reps: reps.toDouble(),
            rir: rir.toDouble(),
          ),
      ];
      expect(loggedDetail(sets), '32 kg · 6, 6, 5 · RIR 1–2');
    });
  });

  group('views', () {
    test('a strength session from its template', () {
      final view = workoutView(
        WorkoutInputs(
          detail: _detail(_workout(), _metrics(timeInZones: [_hrZones])),
          streams: WorkoutStreams.fromJson(_streams(), 'test'),
          activity: DayActivity.fromJson(_activity(), 'test'),
          session: StrengthSession.fromJson(_session(), 'test'),
          exercises: ExerciseList.fromJson(_exercises, 'test').exercises,
          train: TrainDay.fromJson(_trainDay, 'test'),
          zones: Zones.fromJson(_zones, 'test'),
        ),
      );
      expect(view.title, 'Pull B');
      expect(view.sources, 'Garmin · Health Connect');
      expect(view.meta, 'Friday 18 Dec · 6:10–7:02 pm');
      expect(
        [for (final s in view.stats) '${s.value} ${s.label}'],
        [
          '52:04 duration',
          '118 avg bpm',
          '310 kcal',
          '7 hard sets',
          '— kg volume',
          '5.2 strain',
        ],
      );
      final strength = view.strength!;
      expect(strength.routine, 'Pull B');
      expect(strength.linkNote, 'Linked by the session title');
      expect(strength.imported, isFalse);
      expect(
        [for (final e in strength.exercises) '${e.name} ${e.sets} ${e.detail}'],
        [
          'Weighted pull-up 4 × 6 Template · RIR assumed 2',
          'Incline curl 3 × 10–12 Template · RIR assumed 2',
        ],
      );
      expect(
        strength.setsNote,
        startsWith('52 min against your usual 55 min, so sets count at 95%.'),
      );
      // Lats 3.8; biceps 1.9 + 2.85.
      expect(
        [
          for (final m in strength.muscles)
            '${m.name} ${m.readiness} ${m.sets} ${m.low}–${m.high}',
        ],
        ['Biceps 58 4.8 49–67', 'Lats 56 3.8 47–65'],
      );
      final hr = view.blocks.first as ChartBlock;
      expect(hr.note, 'avg 118 · max 152 bpm');
      expect(hr.chart.end, '52:04');
      // The gap in the recording splits the line.
      expect(hr.chart.lines, hasLength(2));
      final zones = view.blocks.last as ZonesBlock;
      expect(zones.link, 'threshold 171 bpm ›');
      expect(
        [for (final z in zones.rows) '${z.range} ${z.time} ${z.percent}%'],
        [
          '< 146 bpm · recovery 22:00 42%',
          '146–154 · aerobic 19:10 37%',
          '155–162 · tempo 8:40 17%',
          '163–171 · threshold 2:14 4%',
          '172+ · VO2max 0:00 0%',
        ],
      );
      expect(view.load!.tss, '41');
      expect(
        view.load!.note,
        "From the template's hard sets and the session's length.",
      );
      expect(view.map, isNull);
      expect(view.activityType, isNull);
    });

    test('a strength session with real sets, and one with no routine', () {
      WorkoutView build(
        Map<String, dynamic> session, {
        String method = 'effort',
      }) => workoutView(
        WorkoutInputs(
          detail: _detail(_workout()),
          activity: DayActivity.fromJson(_activity(method: method), 'test'),
          session: StrengthSession.fromJson(session, 'test'),
          exercises: ExerciseList.fromJson(_exercises, 'test').exercises,
          train: TrainDay.fromJson(_trainDay, 'test'),
        ),
      );
      final imported = build(_session(logged: true));
      expect(imported.stats[3].value, '4');
      expect(imported.stats[4].value, '484');
      expect(imported.strength!.imported, isTrue);
      expect(imported.strength!.linkNote, 'Sets from your Workout Log import');
      expect(
        [
          for (final e in imported.strength!.exercises)
            '${e.name}: ${e.sets} · ${e.detail}',
        ],
        [
          'Weighted pull-up: 3 sets · 20 kg · 6, 6, 5 · RIR 1–2',
          'Incline curl: 1 set · 12 kg · 12',
        ],
      );
      expect(imported.strength!.muscles.first.low, isNull);

      final unlinked = build(_session(routine: false), method: 'heart_rate');
      expect(unlinked.strength!.routine, isNull);
      expect(
        unlinked.strength!.pickNote,
        startsWith('Health Connect sent the session without its sets.'),
      );
      expect(unlinked.stats[3].value, '—');
      expect(
        unlinked.load!.note,
        'From heart rate only until a routine is picked.',
      );
    });

    test(
      'a hike with its route, elevation, splits and the muscles it loaded',
      () {
        final view = workoutView(
          WorkoutInputs(
            detail: _detail(
              _workout(
                sport: 'other',
                typeKey: 'hiking',
                name: null,
                duration: 13330,
                distance: 12400,
              ),
              _metrics(
                sport: 'walk',
                moving: 10680,
                timeInZones: [_hrZones],
                splits: [
                  for (var i = 1; i <= 13; i++)
                    {
                      'number': i,
                      'distance_m': i == 13 ? 400 : 1000,
                      'time_s': i == 13 ? 340 : 900,
                      'pace_s': 900,
                      'avg_hr_bpm': 110,
                      'ascent_m': i < 7 ? 100 : 0,
                      'descent_m': i < 7 ? 0 : 100,
                    },
                ],
              ),
            ),
            streams: WorkoutStreams.fromJson(_streams(route: true), 'test'),
            activity: DayActivity.fromJson(
              _activity(
                sport: 'other',
                typeKey: 'hiking',
                method: 'heart_rate',
                tss: 118,
                strain: 8.9,
              ),
              'test',
            ),
            train: TrainDay.fromJson(_trainDay, 'test'),
            zones: Zones.fromJson(_zones, 'test'),
          ),
        );
        expect(view.title, 'Hike');
        expect(view.meta, 'Friday 18 Dec · 6:10 pm');
        expect(view.map!.points, hasLength(3));
        for (final p in view.map!.points) {
          expect(p.dx, inInclusiveRange(0, 1));
          expect(p.dy, inInclusiveRange(0, 1));
        }
        expect(
          [for (final s in view.stats) '${s.value} ${s.label}'],
          [
            '12.4 km',
            '3:42 hours',
            '+640 m ascent',
            '14:21 avg /km',
            '118 avg bpm',
            '8.9 strain',
          ],
        );
        expect(
          [for (final b in view.blocks) b.runtimeType],
          [ChartBlock, ChartBlock, ZonesBlock],
        );
        final elevation = view.blocks.first as ChartBlock;
        expect(elevation.note, '+640 m · −640 m');
        expect(elevation.chart.end, '12.4 km');
        expect(elevation.chart.area, isTrue);
        final splits = view.splits!;
        expect(splits.note, 'per 2 km');
        expect(
          [for (final r in splits.rows) r.range],
          ['0–2', '2–4', '4–6', '6–8', '8–10', '10–12.4'],
        );
        expect(splits.rows.first.elevation, '+200');
        expect(splits.rows.last.elevation, '−300');
        expect(
          [
            for (final m in view.cardioMuscles!.rows)
              '${m.name} ${m.readiness} ${m.tone.name}',
          ],
          ['Quads 58 mid', 'Calves 64 mid'],
        );
        expect(
          view.load!.note,
          'From heart rate against your threshold, 171 bpm.',
        );
      },
    );

    test('a run: the route, its tiles, its charts and its splits', () {
      final run = enduranceView(
        WorkoutInputs(detail: _runDetail(), streams: _runStreams()),
      );
      expect(run.title, 'Easy run');
      expect(run.map, isNotNull);
      expect(run.map!.points, hasLength(17));
      expect(run.power, isNull);
      expect(
        [for (final t in run.tiles) t.label],
        ['km', 'time', 'avg /km', 'avg HR', 'm elevation'],
      );
      expect(run.tiles.first.value, '8.00');
      expect(
        [for (final c in run.charts) c.style],
        [
          SeriesStyle.heartRate,
          SeriesStyle.pace,
          SeriesStyle.elevation,
          SeriesStyle.cadence,
        ],
      );
      expect(run.splits!.rows, hasLength(8));
      expect(run.intervals, isNull);
      expect(run.powerCurve, isNull);
      expect(run.recovery, isNotNull);
    });

    test(
      'an indoor ride: power against FTP, its curve, and no map or splits',
      () {
        final view = enduranceView(
          WorkoutInputs(
            detail: _rideDetail(),
            streams: _rideStreams(),
            zones: _rideZones,
          ),
        );
        expect(view.title, 'Ride');
        expect(view.map, isNull);
        expect(view.power, isNotNull);
        expect(view.power!.badge, 'Indoor · no GPS');
        expect(
          [for (final t in view.tiles) t.label],
          ['time', 'avg power', 'normalised', 'intensity factor'],
        );
        expect(view.tiles[1].value, '180 W');
        expect(view.tiles[3].value, '0.82');
        // The heart rate is drawn over the power chart, not as a chart of its own.
        expect(view.charts, isEmpty);
        expect(view.splits, isNull);
        expect(view.dynamics, isEmpty);
        expect(view.powerCurve, isNotNull);
      },
    );

    test('a ride without power or streams keeps only what it has', () {
      final view = enduranceView(
        WorkoutInputs(
          detail: WorkoutDetail.fromJson({
            'workout': _workout(
              id: 'garmin:4',
              sport: 'bike',
              typeKey: 'cycling',
              name: 'Commute',
              duration: 1500,
              distance: 7200,
              avgHr: null,
            ),
            'distance_unit': 'km',
            ..._noEffect,
          }, 'test'),
        ),
      );
      expect(view.power, isNull);
      expect(view.map, isNull);
      expect(view.charts, isEmpty);
      expect(view.powerCurve, isNull);
      expect(view.recovery, isNull);
      expect([for (final t in view.tiles) t.label], ['km', 'time']);
    });

    test('a walk without GPS has no map, elevation or splits', () {
      final view = workoutView(
        WorkoutInputs(
          detail: _detail(
            _workout(
              sport: 'other',
              typeKey: 'walking',
              name: null,
              duration: 2290,
              distance: 3100,
            ),
          ),
        ),
      );
      expect(view.title, 'Walk');
      expect(view.map, isNull);
      expect(view.splits, isNull);
      expect(
        [for (final s in view.stats) s.label],
        ['km', 'duration', 'avg /km', 'avg bpm'],
      );
      expect(view.load, isNull);
    });

    test('a pool swim: pace, pace zones against CSS, and the heart rate it ignores', () {
      final view = workoutView(
        WorkoutInputs(
          detail: _detail(
            _workout(
              sport: 'swim',
              typeKey: 'lap_swimming',
              name: null,
              duration: 2480,
              distance: 2000,
              avgHr: 132,
            ),
            _metrics(
              sport: 'swim',
              moving: 2480,
              timeInZones: [
                {
                  'kind': 'swim_pace',
                  'unit': 's_per_100m',
                  'method': 'css',
                  'total_s': 2482,
                  'zones': [
                    {'number': 1, 'low': 132, 'seconds': 1050},
                    {'number': 2, 'low': 120, 'high': 132, 'seconds': 520},
                    {'number': 3, 'low': 114, 'high': 119, 'seconds': 0},
                    {'number': 4, 'low': 109, 'high': 113, 'seconds': 912},
                    {'number': 5, 'high': 109, 'seconds': 0},
                  ],
                },
              ],
            ),
          ),
          streams: WorkoutStreams.fromJson(_streams(speed: true), 'test'),
          activity: DayActivity.fromJson(
            _activity(sport: 'swim', typeKey: 'lap_swimming', method: 'pace'),
            'test',
          ),
          zones: Zones.fromJson(_zones, 'test'),
        ),
      );
      expect(view.title, 'Pool swim');
      expect(
        [for (final s in view.stats) '${s.value} ${s.label}'],
        ['2,000 m', '41:20 moving', '2:04 avg /100 m', '5.2 strain'],
      );
      final pace = view.blocks.first as ChartBlock;
      expect(pace.title, 'Pace');
      expect(pace.note, 'avg 2:04 · best 1:52 /100 m');
      // Faster is higher: the plot is of negative seconds, and the stop is left out.
      expect(pace.chart.lines.single.map((p) => p.dy.round()), [
        -130,
        -112,
        -118,
      ]);
      final zones = view.blocks.last as ZonesBlock;
      expect(zones.link, 'CSS 1:52 /100 m ›');
      expect(zones.rows.first.range, 'slower than 2:12');
      expect(zones.rows[1].range, '2:00–2:12');
      expect(zones.rows.last.range, 'faster than 1:49');
      expect(view.heartRateNote!.summary, 'avg 132 · max 166 bpm');
      expect(
        view.load!.note,
        'From swim pace against your critical swim speed.',
      );
    });

    test('any other workout: its length, heart rate, load and type', () {
      final view = workoutView(
        WorkoutInputs(
          detail: _detail(
            _workout(
              sport: 'other',
              typeKey: 'yoga',
              name: null,
              duration: 2700,
              avgHr: null,
            ),
          ),
          activity: DayActivity.fromJson(
            _activity(sport: 'other', typeKey: 'yoga', tss: 25, strain: 1.9),
            'test',
          ),
        ),
      );
      expect(view.title, 'Yoga');
      expect(
        [for (final s in view.stats) '${s.value} ${s.label}'],
        ['45:00 duration', '— avg bpm', '1.9 strain'],
      );
      expect(view.blocks, isEmpty);
      expect(view.load!.note, '52 min at a moderate effort.');
      expect(view.load!.strain, '1.9');
      expect(view.activityType, 'Yoga');
    });

    test('on a busy day the load adds what the server says it added', () {
      final yoga = _workout(
        sport: 'other',
        typeKey: 'yoga',
        name: null,
        duration: 2700,
        avgHr: null,
      );
      final view = workoutView(
        WorkoutInputs(
          detail: _detail(yoga, null, {
            'local_date': _date,
            'strain': 1.9,
            'tss': 25,
            'tss_method': 'effort',
            'day_strain': 12.4,
            'added': 0.8,
          }),
          activity: DayActivity.fromJson(
            _activity(sport: 'other', typeKey: 'yoga', tss: 25, strain: 1.9),
            'test',
          ),
        ),
      );
      // The tile is the workout's own strain; the load row what it added.
      expect(view.stats.last.value, '1.9');
      expect(view.load!.strain, '0.8');

      // Without the day's activities, the tile still has the workout's strain.
      final alone = workoutView(
        WorkoutInputs(
          detail: _detail(yoga, null, {
            'local_date': _date,
            'strain': 1.9,
            'tss': 25,
            'tss_method': 'effort',
            'day_strain': 1.9,
            'added': 1.9,
          }),
        ),
      );
      expect(alone.stats.last.value, '1.9');
      expect(alone.load, isNull);
    });
  });

  group('the screens', () {
    testWidgets('a strength workout loads, and Change opens Log a routine', (
      tester,
    ) async {
      final server = _FakeServer();
      final router = await _pump(
        tester,
        server,
        WorkoutRoutes.detail('garmin:1', _date),
      );
      expect(
        server.paths,
        containsAll([
          '/api/v1/workouts/garmin%3A1',
          '/api/v1/workouts/garmin%3A1/streams',
          '/api/v1/days/$_date/strain',
          '/api/v1/days/2026-12-19/train',
          '/api/v1/strength-sessions',
          '/api/v1/exercises',
          '/api/v1/zones',
        ]),
      );
      expect(find.text('Pull B'), findsOneWidget);
      expect(find.text('Routine · Pull B'), findsOneWidget);
      expect(find.text('Weighted pull-up'), findsOneWidget);
      expect(find.text('+5.2'), findsOneWidget);
      await tester.tap(find.text('Change'));
      await tester.pumpAndSettle();
      expect(router.state.uri.toString(), TrainRoutes.log('garmin:1'));
    });

    testWidgets('Strain opens a strength workout and a run', (tester) async {
      final server = _FakeServer(
        activities: [
          _activity(),
          {
            ..._activity(id: 'garmin:2', sport: 'run', typeKey: 'running'),
            'name': 'Easy run',
          },
        ],
      );
      final router = await _pump(
        tester,
        server,
        ScoreRoutes.on(ScoreRoutes.strain, _date),
      );
      await tester.tap(find.text('Easy run'));
      await tester.pumpAndSettle();
      expect(router.state.pathParameters['id'], 'garmin:2');
      expect(find.byType(EnduranceScreen), findsOneWidget);
      expect(find.text('Easy run'), findsOneWidget);
      expect(find.text('8.00'), findsOneWidget);
      router.pop();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Pull B'));
      await tester.pumpAndSettle();
      expect(router.state.pathParameters['id'], 'garmin:1');
      expect(find.text('Routine · Pull B'), findsOneWidget);
      await tester.tap(find.text('Strain'));
      await tester.pumpAndSettle();
      expect(router.state.uri.path, ScoreRoutes.strain);
    });

    testWidgets('a failure says so and tries again', (tester) async {
      final server = _FakeServer(status: 500);
      await _pump(tester, server, WorkoutRoutes.detail('garmin:1'));
      expect(find.text("Couldn't load this workout"), findsOneWidget);
      final before = server.paths.length;
      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(server.paths.length, greaterThan(before));
    });

    testWidgets('asks for the splits in the phone\'s distance unit', (
      tester,
    ) async {
      final server = _FakeServer();
      final store = MemoryJsonStore()
        ..values[UnitSettingsController.key] = const UnitSettings(
          distance: UnitPair.imperial,
        ).toJson();
      await _pump(
        tester,
        server,
        WorkoutRoutes.detail('garmin:1'),
        store: store,
      );
      final detail = server.requests.firstWhere(
        (r) => r.path == '/api/v1/workouts/garmin%3A1',
      );
      expect(detail.query['distance_unit'], 'mi');
    });
  });
}

/// An in-memory pulse-api serving one strength workout and what its screen reads, or failing with [status].
class _FakeServer implements ApiTransport {
  _FakeServer({this.status = 200, List<Map<String, dynamic>>? activities})
    : activities = activities ?? [_activity()];

  final int status;
  final List<Map<String, dynamic>> activities;
  final paths = <String>[];
  final requests = <ApiRequest>[];

  @override
  Future<ApiResponse> send(ApiRequest request) async {
    paths.add(request.path);
    requests.add(request);
    if (status != 200) {
      return ApiResponse(
        status,
        jsonEncode({'code': 'internal', 'message': ''}),
      );
    }
    final path = request.path;
    final Object? body = switch (path) {
      '/api/v1/workouts/garmin%3A1' => {
        'workout': _workout(),
        'distance_unit': 'km',
        'metrics': _metrics(timeInZones: [_hrZones]),
        ..._noEffect,
      },
      '/api/v1/workouts/garmin%3A1/streams' => _streams(),
      '/api/v1/workouts/garmin%3A2' => _runDetail().toJson(),
      '/api/v1/workouts/garmin%3A2/streams' => _runStreams().toJson(),
      '/api/v1/strength-sessions' => {
        'sessions': [_session()],
      },
      '/api/v1/exercises' => _exercises,
      '/api/v1/zones' => _zones,
      _ when path.endsWith('/strain') => _strainDay(activities),
      _ when path.endsWith('/train') => _trainDay,
      _ => null,
    };
    if (body == null) {
      return ApiResponse(404, jsonEncode({'code': 'not_found', 'message': ''}));
    }
    return ApiResponse(200, jsonEncode(body));
  }
}

Future<GoRouter> _pump(
  WidgetTester tester,
  _FakeServer server,
  String location, {
  MemoryJsonStore? store,
}) async {
  tester.view
    ..physicalSize = const Size(390, 2400)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final router = GoRouter(
    initialLocation: location,
    routes: [
      GoRoute(
        path: '/',
        builder: (context, state) => const Scaffold(body: Text('Today')),
      ),
      GoRoute(
        path: TrainRoutes.train,
        builder: (context, state) => const Scaffold(body: Text('Train')),
        routes: [
          GoRoute(
            path: 'log',
            builder: (context, state) =>
                const Scaffold(body: Text('Log a routine')),
          ),
        ],
      ),
      ...scoreRoutes(),
      workoutRoute(),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        apiProvider.overrideWithValue(PulseApi(server)),
        clockProvider.overrideWithValue(() => _now),
        jsonStoreProvider.overrideWithValue(store ?? MemoryJsonStore()),
      ],
      child: MaterialApp.router(
        theme: pulseTheme(Brightness.dark),
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}
