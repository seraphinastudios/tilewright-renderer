#!/usr/bin/env node
// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Serves the town of `cover.html` until it is stopped, to try what lies on it in
// any browser. It needs a build of the package. See docs/WEB.md.
//
//   npm run bench:cover

import { serve } from '../test/server.mjs';

const { base } = await serve();
console.log(`${base}/bench/cover.html`);
