# ADR-0004: Add the cloud providers from their documentation

**Status:** Accepted
**Date:** 2027-01-01

## Context

Milestone 4 adds Claude, OpenAI and Gemini next to Mistral. The plan was to record real replies of each one first, as with Mistral ([ADR-0003](0003-mistral-api.md)). That needs a key and some money for each provider, and the user decided not to wait for it.

## Decision

Write each adapter from the official documentation, and let its models be chosen. **No call has been made to the real service of a provider in this document.** Its tests use replies written by hand from the documentation, and each of those files says so.

To limit the harm of a mistake:

- A provider is used only if the user saves its key and allows it in a project. Only Mistral is allowed at the start.
- An event that we do not know changes nothing, an unknown reason to stop is never a success, and a reply without its end is an error.
- If a provider refuses a saved reply, the engine asks once more with text only.
- No error shows or saves the text of the provider, only its code.

## Claude

Messages API, version `2026-10-21` [1][2]. Read on 2027-01-01.

| Topic | What the documentation says, and what we do |
|---|---|
| Reasoning | Signed together with all that came before. It goes back as it came, also when its text is empty, and is left out after the instructions change [3] |
| Input too long | A 400 without a code. Its message starts with "prompt is too long", the only text that we look at [4] |
| Money spent | A 429 with the code `enforced_spend_limit_reached`. We do not try again [5] |
| Spending limit set by the user | A 400 without a code. It looks like any other request that is not valid [5] |
| Refusal | A normal reply with `stop_reason: refusal`. We keep the category and never the explanation [6] |

**Not checked with the real service:**

- That it accepts our requests, for each of the three models.
- That it accepts earlier replies of other providers as plain text, and the reasoning of another Claude model. The documentation says yes to both.
- The change of instructions in the middle of a conversation.
- That the cache is used, and that the cost that we show is the one of the bill.
- How long it can be silent with a hard question. Our exit gives up after 120 seconds.

## OpenAI

Responses API [7]. Read on 2027-01-01, from copies saved between 2026-12-01 and that day. Parts of the reference were not in them: the shape of an `error` event in the middle, which we accept in the two forms that we know, and the full list of fields of each item.

| Topic | What the documentation says, and what we do |
|---|---|
| Storage | `store: false` in every request, and never the identifier of an earlier reply |
| Reasoning | It comes encrypted by default when nothing is stored. Every item goes back with its `phase` [8][9] |
| Tokens written to the cache | In the example, they are part of the input, like the ones read. So we take away both [10] |
| No money left | A 429 with one of several codes. We do not try again [11] |
| Model of another family | It leaves out the reasoning that it cannot read [8] |

**Not checked with the real service:**

- That it accepts our requests, for each of the three models, and our items without the fields that we leave out.
- That a message without its `id` is accepted after the instructions change. The documentation does not say it. If it is refused, the engine asks again with text only.
- That it accepts earlier replies of other providers as plain text.
- That the account can see summaries of the reasoning: some need to be verified first [8].
- That the cost that we show is the one of the bill.

## Gemini

Interactions API, `v1beta` [12]. Read on 2027-01-01, from copies saved between 2026-10-26 and 2026-11-02, the oldest ones of this document. Not in them: how a reply that is blocked ends, and the error of an input that is too long.

| Topic | What the documentation says, and what we do |
|---|---|
| Storage | `store: false` in every request, and never the identifier of an earlier reply |
| Reasoning | Every thought goes back with its signature, also without a summary and after a change of model [13] |
| Reply that is cut | The status `incomplete`, "such as when it hits max_tokens" [12] |
| Tokens | The thoughts are counted apart from the output and charged like it [13]. It does not say how many it wrote to the cache, so we count all the new ones |
| Blocked content | An error with a code such as `safety` or `prohibited_content` [14] |
| Project without billing | The code `failed_precondition`, and `payment_required` without credit [14] |

**Not checked with the real service:**

- That it accepts our requests, for each of the three models, and that the API has not changed since those copies. It is still a beta.
- That a conversation that is not stored works during several turns, which milestone 0 left pending, and that the cache is used in that case.
- That it accepts a step of the model with a reply of another provider. If it refuses it, the conversation cannot go on with Gemini.
- That the thoughts are accepted after the instructions change. The documentation does not say it. If they are refused, the engine asks again with text only.
- The error of a long input. We look for "exceeds the maximum number of tokens", which its older API says. If it is another one, the reply shows the error of a request that is not valid.

## Consequences

- The first real use is the first test. If a provider does not work, the reply shows an error and the other providers go on.
- `node scripts/record-providers.mjs <provider>` records real replies, if the user wants to check one later. They would replace the ones written by hand.

## Sources

1. [Anthropic: create a message](https://platform.claude.com/docs/en/api/messages/create)
2. [Anthropic: streaming](https://platform.claude.com/docs/en/build-with-claude/streaming), [versions](https://platform.claude.com/docs/en/api/versioning)
3. [Anthropic: prefix checks](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking/prefix-checks), [thinking blocks](https://platform.claude.com/docs/en/build-with-claude/thinking/reference/blocks)
4. [Anthropic: context windows](https://platform.claude.com/docs/en/build-with-claude/context-windows)
5. [Anthropic: errors](https://platform.claude.com/docs/en/api/errors)
6. [Anthropic: refusals](https://platform.claude.com/docs/en/build-with-claude/refusals-and-fallback)
7. [OpenAI: streaming events](https://developers.openai.com/api/reference/resources/responses/streaming-events/)
8. [OpenAI: reasoning](https://developers.openai.com/api/docs/guides/reasoning)
9. [OpenAI: conversation state](https://developers.openai.com/api/docs/guides/conversation-state)
10. [OpenAI: prompt caching](https://developers.openai.com/api/docs/guides/prompt-caching)
11. [OpenAI: error codes](https://developers.openai.com/api/docs/guides/error-codes)
12. [Google: Interactions API](https://ai.google.dev/api/interactions-api), [streaming](https://ai.google.dev/gemini-api/docs/streaming)
13. [Google: thinking](https://aistudio.google.com/docs/thinking)
14. [Google: errors](https://ai.google.dev/gemini-api/docs/api-errors)
