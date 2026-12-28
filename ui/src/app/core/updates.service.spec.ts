import { TestBed } from '@angular/core/testing';
import type { ChatUpdate } from '../generated/ChatUpdate';
import { CoreService } from './core.service';
import { UpdatesService } from './updates.service';

describe('UpdatesService', () => {
  let send: (update: ChatUpdate) => void;
  const openUpdates = vi.fn((received: typeof send) => {
    send = received;
    return Promise.resolve();
  });
  const watch = vi.fn(() => Promise.resolve());
  const confirmRead = vi.fn(() => Promise.resolve());

  beforeEach(() => {
    vi.clearAllMocks();
    const core = { openUpdates, watch, confirmRead };
    TestBed.configureTestingModule({ providers: [{ provide: CoreService, useValue: core }] });
  });

  it('opens one channel before it watches', async () => {
    const updates = TestBed.inject(UpdatesService);
    openUpdates.mockRejectedValueOnce(new Error('closed'));
    await expect(updates.watch(['1'])).rejects.toThrow('closed');
    expect(watch).not.toHaveBeenCalled();
    await updates.watch(['1']);
    await updates.watch(['2']);
    expect(openUpdates).toHaveBeenCalledTimes(2);
    expect(watch.mock.calls).toEqual([[['1']], [['2']]]);
  });

  it('gives each update to who listens', async () => {
    const updates = TestBed.inject(UpdatesService);
    await updates.open();
    const listener = vi.fn();
    const stop = updates.listen(listener);
    send({ type: 'reset' });
    stop();
    send({ type: 'reset' });
    expect(listener).toHaveBeenCalledOnce();
  });

  it('confirms what it has read', async () => {
    await TestBed.inject(UpdatesService).open();
    confirmRead.mockRejectedValueOnce(new Error('closed'));
    for (let i = 0; i < 149; i++) send({ type: 'reset' });
    expect(confirmRead.mock.calls).toEqual([[50], [100]]);
  });
});
