// Runs an AiRC daemon inside the application. See ../src/lib.rs.
//
// Strings are UTF-8. A reply is the JSON of a local API response. It is
// valid during the callback only, which runs once, on a background thread.

#ifndef AIRC_H
#define AIRC_H

#include <stdbool.h>

typedef struct AircNode AircNode;

typedef void (*AircReply)(void *_Nullable context, const char *_Nonnull reply);
typedef void (*AircStarted)(void *_Nullable context, const AircNode *_Nullable node,
                            const char *_Nonnull reply);

bool airc_has_identity(const char *_Nonnull dir);

// `suite` is "classic", "post_quantum", or "hybrid".
void airc_create_identity(const char *_Nonnull dir, const char *_Nonnull suite,
                          const char *_Nonnull passphrase, void *_Nullable context,
                          AircReply _Nonnull reply);

void airc_node_start(const char *_Nonnull dir, const char *_Nonnull passphrase, bool loopback,
                     void *_Nullable context, AircStarted _Nonnull started);

void airc_node_call(const AircNode *_Nonnull node, const char *_Nonnull request,
                    void *_Nullable context, AircReply _Nonnull reply);

void airc_node_stop(const AircNode *_Nonnull node, void *_Nullable context,
                    AircReply _Nonnull reply);

void airc_node_free(const AircNode *_Nullable node);

#endif
