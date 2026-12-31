import type { CallInfo } from '../../generated/CallInfo';
import { render } from '../../testing';
import { UsageComponent } from './usage.component';

const call: CallInfo = {
  model: 'Large 4',
  status: 'completed',
  end: 'completed',
  error: null,
  input_tokens: 1200,
  output_tokens: 40,
  cost: 2100,
  cost_is_maximum: false,
  duration_ms: 3400,
  instead_of: null,
  instructions: null,
};

describe('UsageComponent', () => {
  it.each<[string, Partial<CallInfo>, string]>([
    ['everything', {}, '1.240 tokens, 0,0021 $, 3,4 s'],
    ['one token', { input_tokens: 1, output_tokens: 0 }, '1 token, 0,0021 $, 3,4 s'],
    [
      'an unknown cost as unknown',
      { input_tokens: null, output_tokens: null, cost: 98304, cost_is_maximum: true },
      'tokens sin datos, como máximo 0,10 $, 3,4 s',
    ],
    ['nothing spent', { cost: 0, duration_ms: null }, '1.240 tokens, 0,00 $'],
    ['a long time', { duration_ms: 119_600 }, '1.240 tokens, 0,0021 $, 2 min 0 s'],
  ])('shows %s', async (_, change, text) => {
    const { page } = await render(UsageComponent, {}, (fixture) => {
      fixture.componentRef.setInput('call', { ...call, ...change });
      return fixture.whenStable();
    });
    expect(page.textContent.trim()).toBe(text);
  });
});
