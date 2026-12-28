import { button, field, refusal, render } from '../../testing';
import type { SpendingLimits } from '../../generated/SpendingLimits';
import { LimitsComponent } from './limits.component';

describe('LimitsComponent', () => {
  const limits: SpendingLimits = { turn_cost: 1_000_000, turn_calls: 25, day_cost: 5_000_000 };
  const budgets = vi.fn(() => Promise.resolve(limits));
  const saveBudgets = vi.fn(() => Promise.resolve());
  const show = () => render(LimitsComponent, { budgets, saveBudgets });
  const TURN = 'Dinero por respuesta';
  const CALLS = 'Llamadas por respuesta';
  const DAY = 'Dinero por día';

  beforeEach(() => vi.clearAllMocks());

  it('shows the limits in dollars', async () => {
    const { page } = await show();
    expect([TURN, CALLS, DAY].map((label) => field(page, label).value)).toEqual([
      '1,00',
      '25',
      '5,00',
    ]);
  });

  it('shows and saves an empty box as no limit', async () => {
    budgets.mockResolvedValueOnce({ turn_cost: null, turn_calls: 25, day_cost: null });
    const { page, fixture } = await show();
    expect(field(page, TURN).value).toBe('');
    expect(field(page, DAY).value).toBe('');
    expect(field(page, TURN).placeholder).toBe('Sin límite');
    field(page, DAY).value = ' ';
    button(page, 'Guardar límites').click();
    await fixture.whenStable();
    expect(saveBudgets.mock.calls).toEqual([[{ turn_cost: null, turn_calls: 25, day_cost: null }]]);
  });

  it('keeps zero as a limit', async () => {
    const { page, fixture } = await show();
    field(page, TURN).value = '0';
    button(page, 'Guardar límites').click();
    await fixture.whenStable();
    expect(saveBudgets.mock.calls).toEqual([
      [{ turn_cost: 0, turn_calls: 25, day_cost: 5_000_000 }],
    ]);
  });

  it('saves millionths', async () => {
    const { page, fixture } = await show();
    field(page, TURN).value = '0,5';
    field(page, CALLS).value = '10';
    field(page, DAY).value = '2,25';
    button(page, 'Guardar límites').click();
    await fixture.whenStable();
    expect(saveBudgets.mock.calls).toEqual([
      [{ turn_cost: 500_000, turn_calls: 10, day_cost: 2_250_000 }],
    ]);
    expect(page.querySelector('[role=status]')?.textContent).toContain('Límites guardados');
  });

  it.each([
    [TURN, '1.5'],
    [CALLS, '2,5'],
    [CALLS, ''],
    [DAY, 'mucho'],
  ])('refuses "%s" with %j', async (label, text) => {
    const { page, fixture } = await show();
    field(page, label).value = text;
    button(page, 'Guardar límites').click();
    await fixture.whenStable();
    expect(saveBudgets).not.toHaveBeenCalled();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('coma');
  });

  it('explains why the core refused them', async () => {
    saveBudgets.mockRejectedValueOnce(refusal('validation_failed'));
    const { page, fixture } = await show();
    button(page, 'Guardar límites').click();
    await fixture.whenStable();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('no es válido');
  });
});
