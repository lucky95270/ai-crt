#ifndef AICRT_BRIDGING_HEADER_H
#define AICRT_BRIDGING_HEADER_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

const char *ai_crt_mobile_version(void);
int32_t ai_crt_mobile_start(uint16_t port, const char *web_root, const char *data_dir);
void ai_crt_mobile_stop(void);
int32_t ai_crt_mobile_is_running(void);

#ifdef __cplusplus
}
#endif

#endif
