// crates/aqr-ql, for PreviewViewController.swift: the tree of an Aqueous archive, entry 0 the root,
// children sorted
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
typedef struct AqrQlListing AqrQlListing;
typedef struct {
  const char *name;
  const char *target; // of a link alone
  uint64_t size;      // a file's, or the sum under a directory
  uint64_t files;     // under a directory
  int64_t mtime;      // where has_mtime
  bool has_mtime;
  uint8_t kind;       // 0 dir, 1 file, 2 link, 3 other
} AqrQlEntry;
AqrQlListing *aqr_ql_open(const char *path, bool sizes);
void aqr_ql_close(AqrQlListing *l);
const char *aqr_ql_error(const AqrQlListing *l);
bool aqr_ql_encrypted(const AqrQlListing *l);
bool aqr_ql_sized(const AqrQlListing *l);
void aqr_ql_totals(const AqrQlListing *l, uint64_t out[3]);
const AqrQlEntry *aqr_ql_entry(const AqrQlListing *l, uint32_t i);
const uint32_t *aqr_ql_children(const AqrQlListing *l, uint32_t i, size_t *n);
// texts in the language of aqr-l10n's catalogs chosen by aqr_ql_init, freed by aqr_ql_free
void aqr_ql_init(const char *preferred); // BCP 47 tags, a line each
char *aqr_ql_summary(const AqrQlListing *l, uint64_t archive);
char *aqr_ql_column(uint8_t i); // name, items, size, date modified
char *aqr_ql_items(uint64_t n);
char *aqr_ql_size(uint64_t bytes);
void aqr_ql_free(char *s);
