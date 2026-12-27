import { TestBed } from '@angular/core/testing';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { CoreService } from './core.service';

describe('CoreService', () => {
  afterEach(() => clearMocks());

  it('asks the core for the status', async () => {
    const status = {
      app_version: '0.1.0',
      sqlite_version: '3.55.0',
      starts: 2,
      audit_intact: true,
    };
    mockIPC((command) => (command === 'app_status' ? status : undefined));
    expect(await TestBed.inject(CoreService).appStatus()).toEqual(status);
  });
});
