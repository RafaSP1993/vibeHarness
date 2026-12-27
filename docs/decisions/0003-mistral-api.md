# ADR-0003: Use Chat Completions for Mistral, without storage

**Status:** Accepted
**Date:** 2026-12-27

## Context

The harness owns the conversation and does not rely on storage at the provider. Milestone 0 planned to check this with Gemini. The user chose to test Mistral first. The Gemini test stays pending for milestone 4.

Mistral has two APIs that could fit: Chat Completions, its own format, and Responses, compatible with OpenAI's and in public preview [1].

## Decision

Use **Chat Completions**. Both APIs passed every test, so the choice is about stability: Responses is still a preview, and Chat Completions is also the format of other compatible servers, so one adapter shares most of its code.

## Results

Models: Small 4 (`mistral-small-2603`), Medium 3.5 (`mistral-medium-3-5`) and Large 4 (`mistral-large-4-0`).

| Test | Chat Completions | Responses |
|---|---|---|
| Two calls at once, then a tool call and an answer, over three turns | Works, 3 models | Works, 3 models |
| Reasoning returned in later turns | Accepted, as `thinking` parts | Accepted, as readable `reasoning` items |
| Same history without the reasoning | Accepted | Accepted, but the model repeated the two calls once |
| Cached tokens, second to fifth request with the same start | 5,632 of 5,810 (Small), 4,096 of 4,479 (Large) | The same |
| Cache without `prompt_cache_key` | Same result (Small) | Same result (Small) |
| Storage | No such setting | `store: true` is refused, and the default is `false` |

More checks, only on Chat Completions with Medium 3.5:

| Test | Result |
|---|---|
| Call without its result in the history | Error 400, code 3230 |
| Call identifier created by another provider | Accepted |
| Reasoning from Medium sent to Large or Small | Accepted |
| Reasoning changed by hand | Accepted: it is not signed |
| User message right after a tool result | Accepted |
| System message in the middle | Accepted and followed |
| Streaming | Each call arrives whole, and the last event has the usage |

With Small 4 and high reasoning, one run repeated the same tool call four times until our limit stopped it. The history was correct, and the other API did not show it in its single run.

## How it was measured

About 100 requests on 2026-12-27, with invented data and far below the limit of 1 USD. Each case ran once, so this shows what the API accepts, not how often a model fails.

**Not checked:** how long the cache lasts (Mistral does not document it), limits of requests per minute, images, and very long conversations.

## Consequences

- **Reasoning:** keep the `thinking` parts in the replay record and always return them. Mistral says that removing them makes answers worse [2]. As they are not signed, they are untrusted text like any other model output.
- **Every call needs a result.** If the user stops a tool, the adapter must add a result that says so.
- **Repeated calls:** the limit of steps per turn is necessary, and an identical call in a row should stop earlier.
- **Cache:** needs no markers. Keep the start of the prompt identical, and send a random identifier of the conversation as `prompt_cache_key`, as Mistral recommends [3]. Cached tokens cost 10% of the normal price unless the price list says otherwise.
- **Changing model inside Mistral** keeps the reasoning. Changing to another provider still follows the rules of the [message format](../architecture/message-format.md).
- **Not storing the conversation is not the same as keeping nothing.** Mistral only promises not to keep requests with zero data retention, which must be requested [4]. Use of API data for training is a separate setting in its admin panel [5]. The app must explain both when the user adds a key.

## Sources

1. [Mistral: Responses API](https://docs.mistral.ai/studio/conversations/responses)
2. [Mistral: reasoning](https://docs.mistral.ai/inference/conversations/reasoning)
3. [Mistral: prompt caching](https://docs.mistral.ai/inference/conversations/advanced/prompt-caching)
4. [Mistral: zero data retention](https://docs.mistral.ai/admin/monitor-comply/zero-data-retention.md)
5. [Mistral: training opt-out](https://help.mistral.ai/en/articles/455207-can-i-opt-out-of-my-input-or-output-data-being-used-for-training)
