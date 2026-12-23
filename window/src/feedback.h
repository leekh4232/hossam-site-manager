// 「불편한 점 보내기」: 앱에서 GitHub 에 로그인해 이 앱의 저장소에 이슈를 등록함
//
// - 동작 규격은 hossam-repo-sync 저장소의 docs/feedback-spec.md. 모든 Hossam 앱이 같은 방식을 씀
// - 늘 사용자 권한으로 도는 관리 창에서만 함. hsm(관리자)에는 맡기지 않음
// - 토큰과 device_code 는 오류 문구에도 넣지 않음. 화면에 보이는 글은 여기서 만든 것과 GitHub 의 message 뿐임
// - httpPost, send, Account 의 함수는 기다리는 함수라 화면 스레드에서 부르지 않고 inBackground 로 부름
#pragma once

#include "credential.h"

#include <QJsonObject>
#include <QMap>
#include <QString>
#include <QUrl>
#include <atomic>
#include <condition_variable>
#include <functional>
#include <mutex>
#include <optional>

namespace feedback {
extern const QString ISSUES_PAGE, REVOKE_PAGE;
inline constexpr int TITLE_MAX = 256;

// 등록되지 않은 것이 확실한 실패
struct FeedbackError : HsmError {
    using HsmError::HsmError;
};
// 보냈지만 응답을 받지 못해 등록됐는지 모름. 자동으로 다시 보내면 안 됨
struct MaybeRegistered : FeedbackError {
    using FeedbackError::FeedbackError;
};
struct Cancelled : FeedbackError {
    using FeedbackError::FeedbackError;
};

struct Issue {
    int number = 0;
    QString url;
};

// 사용자가 브라우저에 입력할 코드. device_code 는 화면으로 넘기지 않음
struct DeviceCode {
    QString userCode, url;
};

// ---- 쓰던 글

struct Draft {
    QString title, body;
    bool uncertain = false;  // 보냈지만 등록됐는지 모르는 글
};
Draft loadDraft();
// 저장하지 못해도 글은 창에 남아 있으므로 막지 않음. 빈 글이면 파일을 지움
void saveDraft(const Draft &draft);

// ---- 통신

using Headers = QMap<QByteArray, QByteArray>;
struct Answer {
    int status = 0;
    Headers headers;  // 이름은 소문자
    QByteArray body;
};
// 응답을 받지 못함. sent 가 거짓이면 요청이 나가지 않은 것이 확실함
struct NoAnswer {
    bool sent;
};
using Post = std::function<Answer(const QUrl &url, const QByteArray &data, const Headers &headers)>;
extern Post httpPost;  // 시험에서 가짜 서버로 바꿈

// ---- 보내기 한 번

// 취소와 전송 시작이 겹쳐도 둘 중 하나만 일어나게 함
class Job {
public:
    virtual ~Job() = default;
    bool cancel();  // 취소했으면 true. 이미 보내기 시작했으면 false
    void check();   // 취소했으면 Cancelled
    void startPost();
    void endPost();
    bool posting();
    virtual void wait(double seconds);

private:
    void checkLocked() const;
    std::mutex mutex;
    std::condition_variable changed;
    bool cancelled = false;
    bool posting_ = false;  // 이슈 등록 요청을 보내기 시작함. 이때부터는 취소할 수 없음
};

// ---- 로그인

struct Tokens {
    QString access;
    double accessUntil = 0;  // 만료 시각(1970년부터의 초). 0 이면 만료 없음
    QString refresh;
    double refreshUntil = 0;
};

// 이 앱의 GitHub 로그인. 자격 증명 저장소에 보관하고, 쓸 수 없으면 앱이 켜져 있는 동안만 기억함
class Account {
public:
    explicit Account(CredentialStore &store) : store(store) {}
    bool signedIn();
    // 쓸 수 있는 토큰. 만료됐으면 갱신함. 로그인해야 하면 없음
    std::optional<QString> token();
    // 기기 로그인. 코드를 onCode 로 넘기고, 사용자가 브라우저에서 마칠 때까지 기다림
    QString signIn(Job &job, const std::function<void(const DeviceCode &)> &onCode);
    void signOut();  // 저장소에서 지우지 못하면 CredentialError
    void expire();   // 서버가 받지 않는 토큰을 버림

    std::atomic<bool> saved = true;  // 거짓이면 보관하지 못해 앱을 끄면 로그아웃됨

private:
    std::optional<Tokens> load();
    void keep(const std::optional<Tokens> &fresh);
    CredentialStore &store;
    std::mutex mutex;  // 갱신을 동시에 두 번 하면 한쪽의 새 토큰이 무효가 됨
    std::optional<Tokens> tokens;
};
// 창을 닫았다 열어도 이어지는 이 앱의 로그인
Account &appAccount();

// ---- 이슈 등록

// 코드를 보여 줄 때는 DeviceCode, 로그인을 마치고 보내기 시작할 때는 빈 값
using Progress = std::function<void(const std::optional<DeviceCode> &)>;
// 로그인이 필요하면 이어서 하고 이슈를 등록함. about(앱 버전과 운영체제) 말고는 본문에 아무것도 붙이지 않음
Issue send(Account &account, Job &job, const Draft &draft, const QString &about, const Progress &progress);
}
