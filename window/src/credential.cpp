#include "credential.h"

#ifdef Q_OS_WIN
#define NOMINMAX
#include <windows.h>
#include <wincred.h>
#else
#include <Security/Security.h>
#endif

namespace {
// 다른 Hossam 앱과 겹치지 않는 이 앱만의 이름. 토큰을 함께 쓰면 갱신할 때 서로 무효가 됨
// 저장된 로그인을 이어 쓰도록 이름을 바꾸지 않음
const QString SERVICE = QStringLiteral("io.github.leekh4232.hossam-site-manager.feedback");
const QString ACCOUNT = QStringLiteral("github");

#ifdef Q_OS_WIN
class SystemStore : public CredentialStore {
public:
    bool exists() override { return load().has_value(); }

    std::optional<QByteArray> load() override {
        PCREDENTIALW found = nullptr;
        if (!check(CredReadW(wide(SERVICE), CRED_TYPE_GENERIC, 0, &found)))
            return std::nullopt;
        QByteArray value(reinterpret_cast<const char *>(found->CredentialBlob), qsizetype(found->CredentialBlobSize));
        CredFree(found);
        return value;
    }

    void save(const QByteArray &value) override {
        CREDENTIALW c{};
        c.Type = CRED_TYPE_GENERIC;
        c.TargetName = wide(SERVICE);
        c.Comment = wide(TITLE);
        c.UserName = wide(ACCOUNT);
        c.CredentialBlobSize = DWORD(value.size());
        c.CredentialBlob = reinterpret_cast<LPBYTE>(const_cast<char *>(value.constData()));
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;  // 이 컴퓨터의 이 사용자만. 다른 컴퓨터로 옮겨 가지 않음
        check(CredWriteW(&c, 0));
    }

    void remove() override { check(CredDeleteW(wide(SERVICE), CRED_TYPE_GENERIC, 0)); }

private:
    static LPWSTR wide(const QString &text) { return reinterpret_cast<LPWSTR>(const_cast<ushort *>(text.utf16())); }

    // 성공이면 true, 항목이 없으면 false. 나머지는 CredentialError
    static bool check(BOOL ok) {
        if (ok)
            return true;
        DWORD code = GetLastError();
        if (code == ERROR_NOT_FOUND)
            return false;
        throw CredentialError(QStringLiteral("Windows 자격 증명 관리자를 쓸 수 없습니다 (오류 %1).").arg(code));
    }
};
#else
class SystemStore : public CredentialStore {
public:
    bool exists() override { return check(SecItemCopyMatching(Item(), nullptr)); }

    std::optional<QByteArray> load() override {
        Item query;
        CFDictionarySetValue(query, kSecReturnData, kCFBooleanTrue);
        CFTypeRef data = nullptr;
        if (!check(SecItemCopyMatching(query, &data)))
            return std::nullopt;
        QByteArray value = QByteArray::fromCFData(static_cast<CFDataRef>(data));
        CFRelease(data);
        return value;
    }

    void save(const QByteArray &value) override {
        // 있던 항목을 고치지 않고 새로 넣음. 접근 허용 목록이 지금 실행 중인 앱의 것으로 새로 만들어짐
        remove();
        Item item;
        item.setNew(kSecAttrLabel, TITLE.toCFString());  // 키체인 접근을 묻는 창과 키체인 앱에 보이는 이름
        item.setNew(kSecValueData, value.toCFData());
        check(SecItemAdd(item, nullptr));
    }

    void remove() override { check(SecItemDelete(Item())); }

private:
    // 이 앱의 항목을 가리키는 사전
    class Item {
    public:
        Item() {
            CFDictionarySetValue(dict, kSecClass, kSecClassGenericPassword);
            setNew(kSecAttrService, SERVICE.toCFString());
            setNew(kSecAttrAccount, ACCOUNT.toCFString());
        }
        ~Item() { CFRelease(dict); }
        Q_DISABLE_COPY_MOVE(Item)
        operator CFMutableDictionaryRef() const { return dict; }
        // 새로 만든 값을 넣음. 사전이 따로 잡아 두므로 만든 쪽의 몫은 놓음
        void setNew(CFStringRef key, CFTypeRef value) {
            CFDictionarySetValue(dict, key, value);
            CFRelease(value);
        }

    private:
        CFMutableDictionaryRef dict =
            CFDictionaryCreateMutable(nullptr, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    };

    // 성공이면 true, 항목이 없으면 false. 거부·잠김 같은 나머지는 CredentialError
    static bool check(OSStatus status) {
        if (status != errSecSuccess && status != errSecItemNotFound)
            throw CredentialError(QStringLiteral("키체인을 쓸 수 없습니다 (오류 %1).").arg(status));
        return status == errSecSuccess;
    }
};
#endif
}

CredentialStore &systemCredentials() {
    static SystemStore store;
    return store;
}
