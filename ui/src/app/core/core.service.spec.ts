import { TestBed } from '@angular/core/testing';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { ChatUpdate } from '../generated/ChatUpdate';
import { CoreService } from './core.service';

describe('CoreService', () => {
  afterEach(() => clearMocks());

  const limits = { turn_cost: 1, turn_calls: 2, day_cost: 3 };
  const quote = { message_id: '3', start: 0, end: 4 };
  it.each<[string, object, (core: CoreService) => Promise<unknown>]>([
    ['app_status', {}, (core) => core.appStatus()],
    ['protected_open', { section: 'keys' }, (core) => core.openProtected('keys')],
    ['link_open', { url: 'https://example.com/' }, (core) => core.openLink('https://example.com/')],
    ['models_list', { projectId: 'p' }, (core) => core.models('p')],
    [
      'stats_query',
      { projectId: null, from: '2026-12-01', to: '2026-12-31' },
      (core) => core.stats(null, '2026-12-01', '2026-12-31'),
    ],
    ['projects_list', {}, (core) => core.projects()],
    ['projects_create', { id: 'p', name: 'A' }, (core) => core.createProject('p', 'A')],
    [
      'projects_update',
      { id: 'p', version: 1, name: 'B' },
      (core) => core.renameProject('p', 1, 'B'),
    ],
    ['projects_delete', { id: 'p' }, (core) => core.deleteProject('p')],
    ['instructions_get', { projectId: 'p' }, (core) => core.instructions('p')],
    [
      'instructions_save',
      { projectId: 'p', version: 0, body: 'x' },
      (core) => core.saveInstructions('p', 0, 'x'),
    ],
    ['instructions_history', { projectId: 'p' }, (core) => core.instructionsHistory('p')],
    ['instances_list', { projectId: 'p', cursor: 'c' }, (core) => core.conversations('p', 'c')],
    [
      'instances_create',
      { id: '1', projectId: 'p', modelId: 'm' },
      (core) => core.createConversation('1', 'p', 'm'),
    ],
    [
      'instances_update',
      { id: '1', version: 1, title: 'A' },
      (core) => core.renameConversation('1', 1, 'A'),
    ],
    ['instances_delete', { id: '1' }, (core) => core.deleteConversation('1')],
    ['instances_search', { projectId: 'p', words: 'a b' }, (core) => core.search('p', 'a b')],
    ['messages_list', { instanceId: '1', cursor: null }, (core) => core.messages('1')],
    [
      'messages_send',
      { id: '2', instanceId: '1', text: 'Hola', quotes: [], modelId: null },
      (core) => core.sendMessage('2', '1', 'Hola'),
    ],
    [
      'messages_send',
      { id: '2', instanceId: '1', text: 'Hola', quotes: [quote], modelId: 'm' },
      (core) => core.sendMessage('2', '1', 'Hola', [quote], 'm'),
    ],
    ['queue_list', { instanceId: '1' }, (core) => core.waiting('1')],
    ['queue_edit', { id: '2', version: 1, text: 'x' }, (core) => core.editWaiting('2', 1, 'x')],
    ['queue_remove', { id: '2' }, (core) => core.removeWaiting('2')],
    ['queue_send_now', { id: '2' }, (core) => core.sendNow('2')],
    ['turns_stop', { turnId: '3' }, (core) => core.stopTurn('3')],
    ['turns_retry', { turnId: '3', modelId: 'm' }, (core) => core.retryTurn('3', 'm')],
    ['spending_today', {}, (core) => core.spendingToday()],
    ['updates_watch', { instanceIds: ['1'] }, (core) => core.watch(['1'])],
    ['updates_read', { count: 50 }, (core) => core.confirmRead(50)],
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
    ['retention_get', {}, (core) => core.retention()],
    ['retention_save', { days: 30 }, (core) => core.saveRetention(30)],
    ['retention_preview', { days: 30 }, (core) => core.previewRetention(30)],
    ['backups_notice', {}, (core) => core.backupsNotice()],
    ['backups_get', {}, (core) => core.backups()],
    ['backups_create', {}, (core) => core.createBackup()],
    ['backups_folder_pick', {}, (core) => core.pickBackupsFolder()],
    ['backups_restore', { name: 'a', recovery: 'r' }, (core) => core.restoreBackup('a', 'r')],
    ['backup_key_show', {}, (core) => core.recoveryKey()],
    ['backup_key_saved', {}, (core) => core.recoveryKeySaved()],
    ['privacy_panel_open', { provider: 'p' }, (core) => core.openPrivacyPanel('p')],
    ['project_providers_get', { projectId: 'p' }, (core) => core.projectProviders('p')],
    [
      'project_providers_save',
      { projectId: 'p', version: 1, allowed: ['a'], fallback: null },
      (core) => core.saveProjectProviders('p', 1, ['a'], null),
    ],
    ['default_providers_get', {}, (core) => core.defaultProviders()],
    ['local_models_list', {}, (core) => core.localModels()],
    ['local_models_save', { name: 'a', context: 1 }, (core) => core.saveLocalModel('a', 1)],
    ['local_models_remove', { id: 'a' }, (core) => core.removeLocalModel('a')],
    ['default_providers_save', { allowed: ['a'] }, (core) => core.saveDefaultProviders(['a'])],
  ])('calls %s', async (command, input, call) => {
    const received = vi.fn();
    mockIPC((name, body) => {
      received(name, body);
      return 'answer';
    });
    expect(await call(TestBed.inject(CoreService))).toBe('answer');
    expect(received.mock.calls).toEqual([[command, input]]);
  });

  it('opens the channel of the updates', async () => {
    const received = vi.fn();
    let channel: unknown;
    mockIPC((name, body) => {
      expect(name).toBe('updates_open');
      channel = (body as { channel: unknown }).channel;
    });
    await TestBed.inject(CoreService).openUpdates(received);
    (channel as { onmessage: (update: ChatUpdate) => void }).onmessage({ type: 'reset' });
    expect(received.mock.calls).toEqual([[{ type: 'reset' }]]);
  });
});
