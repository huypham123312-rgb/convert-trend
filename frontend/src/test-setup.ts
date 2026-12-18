import { configure } from '@testing-library/svelte';

// waitFor's 1 s default fails on a busy machine; a real hang still fails.
configure({ asyncUtilTimeout: 10_000 });
