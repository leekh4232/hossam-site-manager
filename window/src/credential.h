// 운영체제의 자격 증명 저장소(macOS 키체인, Windows 자격 증명 관리자)에 글 하나를 보관함
//
// security·cmdkey 같은 명령을 부르면 비밀값이 명령줄 인자로 다른 프로세스에 보이므로 OS 함수를 직접 부름
// 파일로는 저장하지 않음. 저장소를 쓸 수 없으면 CredentialError 를 내고, 어떻게 할지는 부른 쪽이 정함
#pragma once

#include "common.h"

#include <QByteArray>
#include <optional>

struct CredentialError : HsmError {
    using HsmError::HsmError;
};

class CredentialStore {
public:
    virtual ~CredentialStore() = default;
    // 보관한 값이 있는지. 값을 읽지 않으므로 맥에서 접근 허용을 묻지 않음
    virtual bool exists() = 0;
    virtual std::optional<QByteArray> load() = 0;
    virtual void save(const QByteArray &value) = 0;
    virtual void remove() = 0;  // 없으면 아무 일도 하지 않음
};

// 이 운영체제의 저장소
CredentialStore &systemCredentials();
