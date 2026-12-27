import { Component } from '@angular/core';
import { StatusComponent } from './status/status.component';

@Component({
  selector: 'app-root',
  imports: [StatusComponent],
  template: `<app-status />`,
})
export class App {}
