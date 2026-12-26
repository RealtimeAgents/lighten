#include "CSecIdentity.h"

// As the SDK of Xcode 26 declares it.
extern SecIdentityRef _Nullable SecIdentityCreate(
    CFAllocatorRef _Nullable allocator, SecCertificateRef _Nonnull certificate, SecKeyRef _Nonnull privateKey);

SecIdentityRef RAIdentityCreate(SecCertificateRef certificate, SecKeyRef key) {
    return SecIdentityCreate(NULL, certificate, key);
}
