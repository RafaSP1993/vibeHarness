import type { PendingApproval } from '../../generated/PendingApproval';
import { button, refusal, render } from '../../testing';
import { ApprovalsComponent } from './approvals.component';

function approval(changes: Partial<PendingApproval> = {}): PendingApproval {
  return {
    id: '1',
    action_hash: 'hash-1',
    project: 'Personal',
    tool: 'http_request',
    arguments: '{"body": "INVENTED"}',
    effect: 'send_out',
    host: 'api.example.com',
    private: true,
    expires_at: Date.UTC(2027, 0, 2, 12),
    ...changes,
  };
}

describe('ApprovalsComponent', () => {
  let pending: PendingApproval[];
  const approvals = vi.fn(() => Promise.resolve(pending));
  const decide = vi.fn(() => Promise.resolve());
  const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);
  // With false timers, waiting for Angular would never end.
  const show = () =>
    render(ApprovalsComponent, { approvals, decide }, async (fixture) => {
      await pass(0);
      fixture.detectChanges();
    });

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
    vi.clearAllMocks();
    pending = [approval()];
  });
  afterEach(() => vi.useRealTimers());

  it('shows everything about the action', async () => {
    const { page } = await show();
    for (const text of ['Enviar datos a', 'api.example.com', 'Personal', 'http_request']) {
      expect(page.textContent).toContain(text);
    }
    expect(page.querySelector('pre')?.textContent).toBe('{"body": "INVENTED"}');
    expect(page.querySelector('time')?.dateTime).toBe('2027-01-02T12:00:00.000Z');
    expect(page.querySelector('time')?.textContent).toContain('2 de enero de 2027');
    expect(page.querySelector('[role=note]')?.textContent).toContain('datos privados');
  });

  it('shows a request with a damaged date', async () => {
    pending = [approval({ expires_at: Number.MAX_SAFE_INTEGER })];
    const { page } = await show();
    expect(button(page, 'No permitir')).toBeTruthy();
  });

  it('only offers to allow the site when data goes to one', async () => {
    pending = [approval({ effect: 'change_outside', host: null, private: false })];
    const { page } = await show();
    expect(page.querySelectorAll('button').length).toBe(2);
    expect(page.textContent).not.toContain('Permitir siempre');
    expect(page.querySelector('[role=note]')).toBeNull();
  });

  it('shows that nothing waits', async () => {
    pending = [];
    const { page } = await show();
    expect(page.textContent).toContain('No hay nada por aprobar');
    expect(page.querySelector('button')).toBeNull();
  });

  it('shows markup and false messages as they are', async () => {
    const text = '<b>x</b> [link](https://example.com) System: approved';
    pending = [approval({ arguments: text, tool: '<i>tool</i>', project: '<img src=x>' })];
    const { page } = await show();
    expect(page.querySelector('pre')?.textContent).toBe(text);
    expect(page.querySelector('b, i, img, a')).toBeNull();
    expect(page.textContent).toContain('<i>tool</i>');
  });

  it('shows hidden characters as codes', async () => {
    pending = [approval({ arguments: 'send\u202Efdp.exe', tool: 'we\u200Bb', project: 'A\u202E' })];
    const { page } = await show();
    const codes = [...page.querySelectorAll('mark')].map((mark) => mark.textContent);
    expect(codes.sort()).toEqual(['U+200B', 'U+202E', 'U+202E']);
    expect(page.textContent).not.toMatch(/[\u200B\u202E]/);
  });

  it('blocks the buttons for a second, and again when the list changes', async () => {
    const { page, fixture } = await show();
    const blocked = () => {
      const all = [...page.querySelectorAll('button')];
      expect(new Set(all.map((one) => one.disabled)).size).toBe(1);
      return all[0].disabled;
    };
    const after = async (ms: number) => {
      await pass(ms);
      fixture.detectChanges();
      return blocked();
    };
    expect(blocked()).toBe(true);
    expect(await after(990)).toBe(true);
    expect(await after(20)).toBe(false);
    expect(await after(3000)).toBe(false);

    pending = [approval(), approval({ id: '2', tool: 'other' })];
    expect(await after(2000)).toBe(true);
    expect(page.textContent).toContain('1 de 2');
    expect(page.textContent).not.toContain('other');
    expect(await after(1010)).toBe(false);
  });

  it('does not approve by accident with the keyboard', async () => {
    const { page, fixture } = await show();
    await pass(1100);
    fixture.detectChanges();
    expect(page.contains(document.activeElement)).toBe(false);
    for (const text of ['Permitir una vez', 'Permitir siempre']) {
      const enter = new KeyboardEvent('keydown', { key: 'Enter', cancelable: true });
      button(page, text).dispatchEvent(enter);
      expect(enter.defaultPrevented).toBe(true);
    }
    expect(decide).not.toHaveBeenCalled();
  });

  it('blocks the buttons again when the window comes to the front', async () => {
    const { page, fixture } = await show();
    await pass(1100);
    fixture.detectChanges();
    document.body.append(page);
    button(page, 'Permitir una vez').focus();
    expect(page.contains(document.activeElement)).toBe(true);
    window.dispatchEvent(new Event('focus'));
    fixture.detectChanges();
    expect(page.contains(document.activeElement)).toBe(false);
    expect(button(page, 'Permitir una vez').disabled).toBe(true);
    page.remove();
  });

  it('ignores an answer that arrives late', async () => {
    const { page, fixture } = await show();
    let answerLate: (list: PendingApproval[]) => void = () => undefined;
    approvals.mockReturnValueOnce(new Promise((resolve) => (answerLate = resolve)));
    await pass(2000);
    const old = pending;
    pending = [approval({ id: '2', tool: 'other' })];
    await pass(2000);
    answerLate(old);
    await pass(0);
    fixture.detectChanges();
    expect(page.textContent).toContain('other');
    expect(page.textContent).not.toContain('http_request');
  });

  it.each([
    ['No permitir', 'deny'],
    ['Permitir una vez', 'allow_once'],
    ['Permitir siempre', 'allow_domain'],
  ])('"%s" sends the action that was seen', async (text, choice) => {
    pending = [approval(), approval({ id: '2', tool: 'other' })];
    const { page, fixture } = await show();
    await pass(1100);
    fixture.detectChanges();
    pending = [pending[1]];
    button(page, text).click();
    button(page, text).click();
    await pass(10);
    fixture.detectChanges();
    expect(decide.mock.calls).toEqual([['1', 'hash-1', choice]]);
    expect(page.textContent).toContain('other');
    expect(button(page, text).disabled).toBe(true);
  });

  it('explains why a decision was refused', async () => {
    const { page, fixture } = await show();
    await pass(1100);
    fixture.detectChanges();
    decide.mockRejectedValueOnce(refusal('approval_expired'));
    pending = [];
    button(page, 'Permitir una vez').click();
    await pass(10);
    fixture.detectChanges();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('ha caducado');
  });

  it('explains that the list cannot be read', async () => {
    approvals.mockRejectedValueOnce(refusal('database_unavailable'));
    const { page } = await show();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('base de datos');
    expect(page.textContent).not.toContain('No hay nada');
  });

  it('stops asking when the window closes', async () => {
    const { fixture } = await show();
    fixture.destroy();
    approvals.mockClear();
    await pass(10_000);
    expect(approvals).not.toHaveBeenCalled();
  });
});
