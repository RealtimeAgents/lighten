// Joining a key and its certificate in memory. The system can since macOS 10.12 and iOS 11.2, but
// Apple's headers declare the function only from the SDKs of Xcode 26 on.
#ifndef C_SEC_IDENTITY_H
#define C_SEC_IDENTITY_H

#include <Security/Security.h>

/// The identity of the certificate and its private key, or NULL when they do not go together.
SecIdentityRef _Nullable RAIdentityCreate(SecCertificateRef _Nonnull certificate, SecKeyRef _Nonnull key)
    CF_RETURNS_RETAINED;

#endif
