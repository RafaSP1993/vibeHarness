import { TestBed } from '@angular/core/testing';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { CoreService } from './core.service';

describe('CoreService', () => {
  afterEach(() => clearMocks());

  const limits = { turn_cost: 1, turn_calls: 2, day_cost: 3 };
  it.each<[string, object, (core: CoreService) => Promise<unknown>]>([
    ['app_status', {}, (core) => core.appStatus()],
    ['protected_open', { section: 'keys' }, (core) => core.openProtected('keys')],
    ['link_open', { url: 'https://example.com/' }, (core) => core.openLink('https://example.com/')],
    ['approvals_list', {}, (core) => core.approvals()],
    [
      'approvals_decide',
      { id: '1', actionHash: 'h', choice: 'deny' },
      (core) => core.decide('1', 'h', 'deny'),
    ],
    ['provider_keys_list', {}, (core) => core.providerKeys()],
    [
      'provider_key_set',
      { provider: 'p', host: 'h', key: 'INVENTED-KEY' },
      (core) => core.setProviderKey('p', 'h', 'INVENTED-KEY'),
    ],
    ['provider_key_delete', { provider: 'p' }, (core) => core.deleteProviderKey('p')],
    ['domains_list', {}, (core) => core.domains()],
    ['domains_save', { projectId: '1', hosts: ['a'] }, (core) => core.saveDomains('1', ['a'])],
    ['budgets_get', {}, (core) => core.budgets()],
    ['budgets_save', { limits }, (core) => core.saveBudgets(limits)],
    ['privacy_panel_open', {}, (core) => core.openPrivacyPanel()],
  ])('calls %s', async (command, input, call) => {
    const received = vi.fn();
    mockIPC((name, body) => {
      received(name, body);
      return 'answer';
    });
    expect(await call(TestBed.inject(CoreService))).toBe('answer');
    expect(received.mock.calls).toEqual([[command, input]]);
  });
});
