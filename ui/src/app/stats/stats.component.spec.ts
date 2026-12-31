import type { ComponentFixture } from '@angular/core/testing';
import { settle } from '../chat/testing';
import type { ModelUse } from '../generated/ModelUse';
import type { Statistics } from '../generated/Statistics';
import { button, expectAccessible, field, refusal, render } from '../testing';
import { StatsComponent } from './stats.component';

function use(id: string, more: Partial<ModelUse> = {}): ModelUse {
  return {
    id,
    name: id,
    provider: 'mistral',
    local: false,
    calls: 10,
    errors: 1,
    input_tokens: 1000,
    cached_tokens: 250,
    output_tokens: 500,
    cost: 1_500_000,
    cost_is_maximum: false,
    first_word: { median: 800, slow: 4100 },
    speed: 62,
    ...more,
  };
}

describe('StatsComponent', () => {
  let answer: Statistics;
  const stats = vi.fn((project: string | null, from: string, to: string) => {
    void [project, from, to];
    return Promise.resolve(answer);
  });
  let page: HTMLElement;
  let fixture: ComponentFixture<StatsComponent>;
  const stable = async () => {
    await settle();
    await fixture.whenStable();
  };
  const start = async () => {
    const projects = [
      { id: 'home', name: 'Personal', version: 1 },
      { id: 'work', name: 'Trabajo', version: 1 },
    ];
    ({ page, fixture } = await render(StatsComponent, { stats }, undefined, {
      inputs: { projects },
    }));
    await stable();
  };
  const choose = async (label: string, value: string) => {
    const select = field(page, label);
    select.value = value;
    select.dispatchEvent(new Event('change'));
    await stable();
  };
  const cells = (row: number) =>
    [...page.querySelectorAll('.models tbody tr')[row].children].map((one) =>
      one.textContent.replace(/\s+/g, ' ').trim(),
    );
  const names = () =>
    [...page.querySelectorAll('.models tbody th')].map((one) => one.textContent.trim());

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'], now: new Date(2026, 11, 31, 10) });
    stats.mockClear();
    answer = {
      models: [
        use('Large'),
        use('Opus', { provider: 'anthropic', cost: 4_000, calls: 2 }),
        use('Llama', { provider: 'ollama', local: true, cost: 0, calls: 30 }),
      ],
      days: [
        { day: '2026-12-31', model_id: 'Large', cost: 1_500_000 },
        { day: '2026-12-30', model_id: 'Opus', cost: 4_000 },
        { day: '2026-12-30', model_id: 'Llama', cost: 0 },
      ],
    };
  });
  afterEach(() => vi.useRealTimers());

  it('shows the total and one row per model', async () => {
    await start();
    expect(stats.mock.calls).toEqual([[null, '2026-12-02', '2026-12-31']]);
    expect(page.querySelector('.total')?.textContent).toContain('1,50 $');
    expect(page.querySelector('.total')?.textContent).toContain('42 llamadas');
    expect(cells(0)).toEqual([
      'Large Mistral',
      '10',
      '1',
      '1500',
      '25 %',
      '1,50 $',
      '0,8 s lentas: 4,1 s',
      '62 tokens/s',
    ]);
    // Under a cent, it is not zero.
    expect(cells(1)[5]).toBe('0,004 $');
    expect(cells(2)[5]).toBe('Gratis');
    expect(page.textContent).toContain('no mide la calidad');
    await expectAccessible(page);
  });

  it('says what is not exact and what is not known', async () => {
    const unknown = { input_tokens: 0, cached_tokens: 0, output_tokens: 0 };
    const more = { ...unknown, cost_is_maximum: true, first_word: null, speed: null };
    answer.models = [use('Large', more)];
    await start();
    expect(cells(0).slice(3)).toEqual(['–', '–', '1,50 $ como máximo', '–', '–']);
    expect(page.querySelector('.total')?.textContent).toMatch(/Como máximo\s+1,50 \$/);
  });

  it('filters by days and project', async () => {
    await start();
    await choose('Días', '7');
    expect(stats.mock.lastCall).toEqual([null, '2026-12-25', '2026-12-31']);
    expect(page.querySelectorAll('.bar')).toHaveLength(7);
    await choose('Proyecto', 'work');
    expect(stats.mock.lastCall).toEqual(['work', '2026-12-25', '2026-12-31']);
    await choose('Proyecto', '');
    expect(stats.mock.lastCall?.[0]).toBeNull();
  });

  it('ignores a late answer of an earlier filter', async () => {
    await start();
    let late: (answer: Statistics) => void = () => undefined;
    stats.mockReturnValueOnce(new Promise((done) => (late = done)));
    await choose('Días', '7');
    answer = {
      models: [use('Newest')],
      days: [{ day: '2026-12-31', model_id: 'Newest', cost: 1 }],
    };
    await choose('Días', '90');
    late({ models: [use('Late')], days: [] });
    await stable();
    expect(names()).toEqual([expect.stringContaining('Newest')]);
    expect(page.querySelectorAll('.bar')).toHaveLength(90);
  });

  it('sorts by each column, with the unknown ones at the end', async () => {
    answer.models[1].speed = null;
    answer.models[2].speed = 10;
    await start();
    const first = () => names().map((name) => name.split(/\s/)[0]);
    expect(first()).toEqual(['Large', 'Opus', 'Llama']);
    await clickOn('Velocidad');
    expect(first()).toEqual(['Large', 'Llama', 'Opus']);
    const header = () => button(page, 'Velocidad').closest('th')?.getAttribute('aria-sort');
    expect(header()).toBe('descending');
    await clickOn('Velocidad');
    expect(first()).toEqual(['Llama', 'Large', 'Opus']);
    expect(header()).toBe('ascending');
    await clickOn('Modelo');
    expect(first()).toEqual(['Large', 'Llama', 'Opus']);
  });
  const clickOn = async (text: string) => {
    button(page, text).click();
    await stable();
  };

  it('has the bars of each day in a table too', async () => {
    await start();
    const bars = page.querySelectorAll('.bar');
    expect(bars).toHaveLength(30);
    expect(bars[29].querySelectorAll('[data-provider=mistral]')).toHaveLength(1);
    // The local models cost nothing.
    expect(bars[28].children).toHaveLength(1);
    const legend = page.querySelector('.legend')?.textContent;
    expect(legend).toContain('Anthropic');
    expect(legend).not.toContain('Ollama');
    const rows = page.querySelectorAll('details tbody tr');
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain('31 dic');
    expect(rows[0].textContent).toContain('1,50 $');
    bars[28].dispatchEvent(new Event('pointerenter'));
    await stable();
    expect(page.querySelector('.reading')?.textContent).toContain('Anthropic 0,004 $');
  });

  it('says when there is nothing yet', async () => {
    answer = { models: [], days: [] };
    await start();
    expect(page.textContent).toContain('No hay llamadas en estos días');
    expect(page.querySelector('table')).toBeNull();
    await expectAccessible(page);
  });

  it('explains why it cannot be read, and tries again with another filter', async () => {
    stats.mockRejectedValueOnce(refusal('database_unavailable'));
    await start();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('base de datos');
    await choose('Días', '7');
    expect(page.querySelector('[role=alert]')).toBeNull();
    expect(names()).toHaveLength(3);
  });
});
