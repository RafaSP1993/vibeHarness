import { Injectable } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import type { AppStatus } from '../generated/AppStatus';

/** The only place that calls the Rust core. */
@Injectable({ providedIn: 'root' })
export class CoreService {
  appStatus(): Promise<AppStatus> {
    return invoke<AppStatus>('app_status');
  }
}
