// The inbox card's invented notifications, as the inbox shows them. No real person's data.
import 'package:pulse/notifications/inbox_data.dart';

export 'package:pulse/notifications/inbox_data.dart';

/// A routine question waiting (or answered), a plan change, morning recovery, an insight and Garmin problems.
InboxView sampleInbox({bool answered = false}) => InboxView(
  groups: [
    InboxGroup('Today', [
      InboxEntry(
        id: 'n-7',
        icon: InboxIcon.routine,
        title: 'Which routine?',
        subtitle: 'Strength session 6:10–7:02 pm',
        time: '7:05 pm',
        unread: !answered,
        sessionId: 'garmin:1001',
        choices: answered
            ? const []
            : const [
                InboxChoice('Legs A', routineId: 'r-legs-a'),
                InboxChoice('Push A', routineId: 'r-push-a'),
                InboxChoice('Other'),
              ],
        answered: answered ? 'Logged as Legs A' : null,
      ),
      const InboxEntry(
        id: 'n-6',
        icon: InboxIcon.plan,
        title: 'Plan changed',
        subtitle: "Tomorrow's long run moves to Sunday: rain from 9 am.",
        time: '2:14 pm',
        unread: true,
      ),
      const InboxEntry(
        id: 'n-5',
        icon: InboxIcon.recovery,
        title: 'Recovery 82 · ready to push',
        subtitle: 'Strain target 14–18 today.',
        time: '6:52 am',
      ),
    ]),
    const InboxGroup('Yesterday', [
      InboxEntry(
        id: 'n-4',
        icon: InboxIcon.sleep,
        title: 'Early nights pay off',
        subtitle: "Sleep score 9 higher when you're in bed before 11 pm.",
        time: '8:10 am',
      ),
      InboxEntry(
        id: 'n-3',
        icon: InboxIcon.recovery,
        title: 'Recovery 54 · go easier',
        subtitle: 'Strain target 8–11 today.',
        time: '6:48 am',
      ),
    ]),
    const InboxGroup('Earlier', [
      InboxEntry(
        id: 'n-2',
        icon: InboxIcon.warning,
        title: 'Garmin key expires in 5 days',
        subtitle: 'Renew it in Settings, so your syncs keep running.',
        time: 'Mon',
      ),
      InboxEntry(
        id: 'n-1',
        icon: InboxIcon.sync,
        title: 'Garmin sync keeps failing',
        subtitle: '3 tries overnight. Pulse keeps trying; check your Garmin key if it goes on.',
        time: 'Sun',
      ),
    ]),
  ],
);
