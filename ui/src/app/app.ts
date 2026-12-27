import { Component } from '@angular/core';
import { ProtectedComponent } from './protected/protected.component';
import { StatusComponent } from './status/status.component';

@Component({
  selector: 'app-root',
  imports: [ProtectedComponent, StatusComponent],
  template: `
    @if (section) {
      <app-protected [section]="section" />
    } @else {
      <app-status />
    }
  `,
})
export class App {
  // Changing it in the main window gives no permissions: the core checks the window.
  protected readonly section = location.hash.slice(1);
}
