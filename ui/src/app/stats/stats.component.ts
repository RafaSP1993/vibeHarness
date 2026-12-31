import { Component, computed, inject, input, output, signal } from '@angular/core';
import { CoreService } from '../core/core.service';
import { Problem, explain } from '../core/errors';
import type { ModelUse } from '../generated/ModelUse';
import type { ProjectInfo } from '../generated/ProjectInfo';
import type { Statistics } from '../generated/Statistics';
import { duration, money } from '../chat/words';
import { ProblemComponent } from '../shared/problem.component';
import { providerName } from '../shared/providers';
import { Day, byDay, lastDays, roundTop } from './days';

const NOT_KNOWN = '–';
const whole = new Intl.NumberFormat('es');
const percent = new Intl.NumberFormat('es', { style: 'percent' });
const short = new Intl.DateTimeFormat('es', { day: 'numeric', month: 'short' });

type Column = 'name' | 'calls' | 'errors' | 'tokens' | 'cached' | 'cost' | 'first' | 'speed';

/** A row of the table. `null` is not known. */
interface Row {
  id: string;
  provider: string;
  values: Record<Exclude<Column, 'name'>, number | null> & { name: string };
  cost: string;
  /** The real cost is not known. */
  maximum: boolean;
  slow: string | null;
}

/** What was spent and how fast each model was. */
@Component({
  selector: 'app-stats',
  imports: [ProblemComponent],
  templateUrl: './stats.component.html',
  styleUrl: './stats.component.scss',
})
export class StatsComponent {
  private readonly core = inject(CoreService);

  readonly projects = input.required<ProjectInfo[]>();
  readonly closed = output();

  protected readonly periods = [7, 30, 90];
  protected readonly columns: [Column, string][] = [
    ['name', 'Modelo'],
    ['calls', 'Llamadas'],
    ['errors', 'Errores'],
    ['tokens', 'Tokens'],
    ['cached', 'De la caché'],
    ['cost', 'Coste'],
    ['first', 'Primera palabra'],
    ['speed', 'Velocidad'],
  ];
  protected readonly period = signal(30);
  /** Empty for all of them. */
  protected readonly project = signal('');
  protected readonly problem = signal<Problem | null>(null);
  /** With the days that were asked for. */
  protected readonly shown = signal<{ stats: Statistics; days: string[] } | null>(null);
  protected readonly sorted = signal<{ by: Column; down: boolean }>({ by: 'cost', down: true });
  protected readonly pointed = signal<Day | null>(null);
  private asked = 0;

  protected readonly total = computed(() => {
    const models = this.shown()?.stats.models ?? [];
    const calls = models.reduce((sum, model) => sum + model.calls, 0);
    const cost = models.reduce((sum, model) => sum + model.cost, 0);
    return {
      calls: `${whole.format(calls)} ${calls === 1 ? 'llamada' : 'llamadas'}`,
      cost: money(cost),
      maximum: models.some((model) => model.cost_is_maximum),
    };
  });
  protected readonly days = computed(() => {
    const shown = this.shown();
    return shown ? byDay(shown.days, shown.stats) : [];
  });
  /** From the newest one. */
  protected readonly spent = computed(() =>
    this.days()
      .filter((day) => day.total > 0)
      .reverse(),
  );
  protected readonly top = computed(() =>
    roundTop(Math.max(...this.days().map((day) => day.total), 0)),
  );
  /** Only the providers that cost something. */
  protected readonly legend = computed(() => {
    const providers = this.days().flatMap((day) => day.parts.map((part) => part.provider));
    return [...new Set(providers)].sort((a, b) => a.localeCompare(b));
  });
  protected readonly rows = computed(() => {
    const { by, down } = this.sorted();
    const rows = (this.shown()?.stats.models ?? []).map(rowOf);
    return rows.sort((one, other) => {
      const [a, b] = [one.values[by], other.values[by]];
      if (a === null || b === null) return Number(a === null) - Number(b === null);
      const order =
        typeof a === 'string' ? a.localeCompare(String(b), 'es') : Number(a) - Number(b);
      return down ? -order : order;
    });
  });

  protected readonly money = money;
  protected readonly providerName = providerName;

  constructor() {
    void this.read();
  }

  protected choosePeriod(value: string): void {
    this.period.set(Number(value));
    void this.read();
  }

  protected chooseProject(id: string): void {
    this.project.set(id);
    void this.read();
  }

  /** The numbers go first from the highest, and the names from the A. */
  protected sort(by: Column): void {
    this.sorted.update((now) => ({ by, down: now.by === by ? !now.down : by !== 'name' }));
  }

  protected orderOf(column: Column): string | null {
    const { by, down } = this.sorted();
    if (by !== column) return null;
    return down ? 'descending' : 'ascending';
  }

  protected dayName(day: string): string {
    return short.format(new Date(`${day}T12:00`));
  }

  protected number(value: number | null): string {
    return value === null ? NOT_KNOWN : whole.format(value);
  }

  protected part(value: number | null): string {
    return value === null ? NOT_KNOWN : percent.format(value);
  }

  protected time(value: number | null): string {
    return value === null ? NOT_KNOWN : duration(value);
  }

  protected costIn(day: Day, provider: string): string {
    const part = day.parts.find((one) => one.provider === provider);
    return part ? money(part.cost) : money(0);
  }

  private async read(): Promise<void> {
    const asked = ++this.asked;
    const days = lastDays(this.period(), new Date());
    this.pointed.set(null);
    try {
      const stats = await this.core.stats(this.project() || null, days[0], days[days.length - 1]);
      if (asked !== this.asked) return;
      this.shown.set({ stats, days });
      this.problem.set(null);
    } catch (error) {
      if (asked !== this.asked) return;
      // The numbers of another filter would be wrong.
      this.shown.set(null);
      this.problem.set(explain(error));
    }
  }
}

function rowOf(model: ModelUse): Row {
  // Every call sends something, so a zero is that nobody said it.
  const known = model.input_tokens > 0;
  return {
    id: model.id,
    provider: model.provider,
    values: {
      name: model.name,
      calls: model.calls,
      errors: model.errors,
      tokens: known ? model.input_tokens + model.output_tokens : null,
      cached: known ? model.cached_tokens / model.input_tokens : null,
      cost: model.cost,
      first: model.first_word?.median ?? null,
      speed: model.speed,
    },
    cost: model.local ? 'Gratis' : money(model.cost),
    maximum: model.cost_is_maximum && !model.local,
    slow: model.first_word && duration(model.first_word.slow),
  };
}
