#include "feedback.h"

#include "backend.h"

#include <QDateTime>
#include <QDir>
#include <QElapsedTimer>
#include <QEventLoop>
#include <QFile>
#include <QFileInfo>
#include <QJsonDocument>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QSaveFile>
#include <QUrlQuery>
#include <algorithm>
#include <chrono>
#include <cstring>
#include <memory>

namespace feedback {
namespace {
// 모든 Hossam 앱이 함께 쓰는 GitHub App 의 Client ID(공개해도 되는 값)
const QString CLIENT_ID = QStringLiteral("Iv23li9tblDqvQfLGF2q");
const QString REPO = QStringLiteral("leekh4232/mallang-site-manager");
const QString GITHUB = QStringLiteral("https://github.com/");
const QUrl DEVICE_URL(GITHUB + "login/device/code");
const QUrl TOKEN_URL(GITHUB + "login/oauth/access_token");
const QUrl ISSUES_URL("https://api.github.com/repos/" + REPO + "/issues");
const QString DEVICE_GRANT = QStringLiteral("urn:ietf:params:oauth:grant-type:device_code");

constexpr int TIMEOUT_MS = 30000;
constexpr double REFRESH_EARLY = 300;  // 만료되기 5분 전부터 갱신함

// 로그인 서버에 닿지 못했거나 서버가 잠시 답하지 못함
struct Unreachable : FeedbackError {
    using FeedbackError::FeedbackError;
};
// 토큰이 더는 통하지 않음(HTTP 401)
struct Unauthorized : FeedbackError {
    using FeedbackError::FeedbackError;
};

// 한 번만 읽을 수 있는 요청 본문
// Qt 는 응답을 기다리다 연결이 끊기면 POST 도 스스로 다시 보냄. 되감을 수 없는 본문이면 다시 보내지 못하므로 이슈가 두 번 등록되지 않음
// 본문은 서버에 연결한 뒤에야 읽으므로, 읽지 않았으면 요청이 나가지 않은 것이 확실함
class OneShotBody : public QIODevice {
public:
    explicit OneShotBody(const QByteArray &data) : data(data) { open(ReadOnly | Unbuffered); }
    bool isSequential() const override { return true; }
    qint64 bytesAvailable() const override { return data.size() - at + QIODevice::bytesAvailable(); }
    bool taken() const { return at > 0; }

protected:
    qint64 readData(char *to, qint64 max) override {
        qint64 n = std::min<qint64>(max, data.size() - at);
        std::memcpy(to, data.constData() + at, size_t(n));
        at += n;
        return n;
    }
    qint64 writeData(const char *, qint64) override { return -1; }

private:
    QByteArray data;
    qint64 at = 0;
};

Answer post(const QUrl &url, const QByteArray &data, const Headers &headers) {
    QNetworkRequest req(url);
    req.setRawHeader("User-Agent", "mallang-site-manager");
    for (auto it = headers.begin(); it != headers.end(); ++it)
        req.setRawHeader(it.key(), it.value());
    req.setHeader(QNetworkRequest::ContentLengthHeader, data.size());
    req.setAttribute(QNetworkRequest::DoNotBufferUploadDataAttribute, true);
    req.setAttribute(QNetworkRequest::Http2AllowedAttribute, false);
    // 다른 주소로 넘어가지 않음. 넘어가면 토큰이 든 헤더까지 그 주소로 보냄
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute, QNetworkRequest::ManualRedirectPolicy);
    req.setTransferTimeout(TIMEOUT_MS);
    OneShotBody body(data);
    QNetworkAccessManager net;
    std::unique_ptr<QNetworkReply> reply(net.post(req, &body));
    QEventLoop loop;
    QObject::connect(reply.get(), &QNetworkReply::finished, &loop, &QEventLoop::quit);
    if (!reply->isFinished())
        loop.exec();
    int status = reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
    if (!status)
        throw NoAnswer{body.taken()};
    Headers got;
    for (const auto &[name, value] : reply->rawHeaderPairs())
        got.insert(name.toLower(), value);
    return {status, got, reply->readAll()};
}

// 로그인 서버에 물음. GitHub 은 실패도 {"error": …} 로 답하므로 그대로 돌려줌
QJsonObject loginPost(const QUrl &url, const QList<QPair<QString, QString>> &fields = {}) {
    QUrlQuery form{{"client_id", CLIENT_ID}};
    for (const auto &[key, value] : fields)
        form.addQueryItem(key, QString::fromLatin1(QUrl::toPercentEncoding(value)));
    Answer a;
    try {
        a = httpPost(url, form.toString(QUrl::FullyEncoded).toLatin1(),
                     {{"Accept", "application/json"}, {"Content-Type", "application/x-www-form-urlencoded"}});
    } catch (const NoAnswer &) {
        throw Unreachable("GitHub에 연결하지 못했습니다. 인터넷 연결을 확인한 뒤 다시 보내세요.");
    }
    if (a.status == 429 || a.status >= 500)
        throw Unreachable(QStringLiteral("GitHub 로그인이 잠시 되지 않습니다 (HTTP %1). 조금 뒤에 다시 보내세요.").arg(a.status));
    QJsonObject o = QJsonDocument::fromJson(a.body).object();
    if (a.status != 200 && !o.contains("error"))
        throw FeedbackError(QStringLiteral("GitHub 로그인을 시작하지 못했습니다 (HTTP %1).").arg(a.status));
    return o;
}

QString loginError(const QString &error) {
    static const QHash<QString, QString> known = {
        {"expired_token", "로그인 코드의 시간이 지났습니다. 다시 보내면 새 코드를 받습니다."},
        {"access_denied", "GitHub에서 로그인을 취소했습니다. 다시 보내면 새 코드를 받습니다."},
        {"device_flow_disabled", "이 앱의 GitHub 로그인이 꺼져 있습니다. 앱을 만든 사람이 설정을 고쳐야 합니다."},
        {"incorrect_client_credentials", "이 앱의 GitHub 로그인 설정이 맞지 않습니다. 앱을 만든 사람이 고쳐야 합니다."}};
    if (known.contains(error))
        return known[error];
    return error.isEmpty() ? QStringLiteral("GitHub 로그인에 실패했습니다.")
                           : QStringLiteral("GitHub 로그인에 실패했습니다 (%1).").arg(error);
}

double now() {
    return QDateTime::currentMSecsSinceEpoch() / 1000.0;
}

bool alive(double until, double early = 0) {
    return until <= 0 || now() < until - early;
}

// 토큰 응답을 읽음. 토큰이 없으면(오류 응답) 빈 값
std::optional<Tokens> parseTokens(const QJsonObject &o) {
    if (o["access_token"].toString().isEmpty())
        return std::nullopt;
    auto until = [&o](const char *key) {
        double seconds = o[key].toDouble();
        return seconds > 0 ? now() + seconds : 0;
    };
    return Tokens{o["access_token"].toString(), until("expires_in"), o["refresh_token"].toString(),
                  until("refresh_token_expires_in")};
}

QString draftFile() {
    return Backend::dataDir() + "/feedback-draft.json";
}

QString issueBody(const QString &body, const QString &about) {
    QString text = body.trimmed();
    return (text.isEmpty() ? QString() : text + "\n\n") + "---\n\n" + about;
}

QString refusal(const Answer &a) {
    if (a.status == 429 || a.headers.contains("retry-after") || a.headers.value("x-ratelimit-remaining") == "0")
        return "짧은 시간에 요청이 많아 GitHub이 잠시 막았습니다. 조금 뒤에 다시 보내세요";
    switch (a.status) {
    case 403:
        return "이 계정으로는 이슈를 등록할 수 없다고 GitHub이 답했습니다. 앱의 권한이나 저장소·계정의 제한 때문일 수 있습니다";
    case 404: return "저장소를 찾지 못했거나, 이 로그인으로는 그 저장소에 이슈를 등록할 수 없습니다";
    case 410: return "이 저장소는 지금 이슈를 받지 않습니다";
    case 422: return "GitHub이 제목이나 내용을 받지 않았습니다";
    default: return "GitHub이 요청을 받지 않았습니다";
    }
}

Issue createIssue(const QString &token, const QString &title, const QString &body) {
    const MaybeRegistered unknown("GitHub의 응답을 받지 못해 등록됐는지 알 수 없습니다.");
    Answer a;
    try {
        a = httpPost(ISSUES_URL, QJsonDocument(QJsonObject{{"title", title}, {"body", body}}).toJson(QJsonDocument::Compact),
                     {{"Accept", "application/vnd.github+json"}, {"Content-Type", "application/json"},
                      {"X-GitHub-Api-Version", "2026-03-10"}, {"Authorization", "Bearer " + token.toUtf8()}});
    } catch (const NoAnswer &e) {
        if (e.sent)
            throw unknown;
        throw FeedbackError("GitHub에 연결하지 못해 보내지 못했습니다. 인터넷 연결을 확인한 뒤 다시 보내세요.");
    }
    QJsonObject o = QJsonDocument::fromJson(a.body).object();
    if (a.status < 300) {
        Issue issue{o["number"].toInt(), o["html_url"].toString()};
        if (issue.number <= 0 || !issue.url.startsWith(GITHUB))
            throw unknown;
        return issue;
    }
    if (a.status >= 500)
        throw unknown;  // 등록한 뒤에 응답만 실패했을 수 있음
    if (a.status == 401)
        throw Unauthorized("GitHub이 로그인을 받지 않았습니다. 로그아웃한 뒤 다시 보내세요.");
    QString text = QStringLiteral("%1 (HTTP %2).").arg(refusal(a)).arg(a.status);
    QString message = o["message"].toString().left(300);
    throw FeedbackError(message.isEmpty() ? text : text + "\nGitHub의 답: " + message);
}
}

const QString ISSUES_PAGE = GITHUB + REPO + "/issues";
const QString REVOKE_PAGE = GITHUB + "settings/apps/authorizations";
Post httpPost = post;

// ---- 쓰던 글

Draft loadDraft() {
    QFile f(draftFile());
    if (!f.open(QIODevice::ReadOnly))
        return {};
    QJsonObject o = QJsonDocument::fromJson(f.readAll()).object();
    return {o["title"].toString(), o["body"].toString(), o["uncertain"].toBool()};
}

void saveDraft(const Draft &draft) {
    if (draft.title.trimmed().isEmpty() && draft.body.trimmed().isEmpty()) {
        QFile::remove(draftFile());
        return;
    }
    QDir().mkpath(QFileInfo(draftFile()).path());
    QSaveFile f(draftFile());
    if (f.open(QIODevice::WriteOnly)) {
        f.write(QJsonDocument(QJsonObject{{"title", draft.title}, {"body", draft.body}, {"uncertain", draft.uncertain}}).toJson());
        f.commit();
    }
}

// ---- 보내기 한 번

bool Job::cancel() {
    std::lock_guard lock(mutex);
    if (posting_)
        return false;
    cancelled = true;
    changed.notify_all();
    return true;
}

void Job::check() {
    std::lock_guard lock(mutex);
    checkLocked();
}

void Job::checkLocked() const {
    if (cancelled)
        throw Cancelled("취소했습니다.");
}

void Job::startPost() {
    std::lock_guard lock(mutex);
    checkLocked();
    posting_ = true;
}

void Job::endPost() {
    std::lock_guard lock(mutex);
    posting_ = false;
}

bool Job::posting() {
    std::lock_guard lock(mutex);
    return posting_;
}

void Job::wait(double seconds) {
    std::unique_lock lock(mutex);
    changed.wait_for(lock, std::chrono::duration<double>(seconds), [this] { return cancelled; });
    checkLocked();
}

// ---- 로그인

bool Account::signedIn() {
    std::lock_guard lock(mutex);
    if (tokens)
        return true;
    try {
        return store.exists();
    } catch (const CredentialError &) {
        return false;
    }
}

std::optional<QString> Account::token() {
    std::lock_guard lock(mutex);
    if (!tokens)
        tokens = load();
    if (!tokens)
        return std::nullopt;
    if (alive(tokens->accessUntil, REFRESH_EARLY))
        return tokens->access;
    std::optional<Tokens> fresh;
    if (!tokens->refresh.isEmpty() && alive(tokens->refreshUntil))
        fresh = parseTokens(loginPost(TOKEN_URL, {{"grant_type", "refresh_token"}, {"refresh_token", tokens->refresh}}));
    keep(fresh);
    return fresh ? std::optional(fresh->access) : std::nullopt;
}

QString Account::signIn(Job &job, const std::function<void(const DeviceCode &)> &onCode) {
    QJsonObject d = loginPost(DEVICE_URL);
    job.check();
    DeviceCode code{d["user_code"].toString(), d["verification_uri"].toString()};
    const QString secret = d["device_code"].toString();
    if (secret.isEmpty() || code.userCode.isEmpty() || !code.url.startsWith(GITHUB))
        throw FeedbackError(loginError(d["error"].toString()));
    const double limit = d["expires_in"].toDouble(900);
    double interval = d["interval"].toDouble(5);
    QElapsedTimer elapsed;
    elapsed.start();
    onCode(code);
    while (true) {
        job.wait(interval);
        if (elapsed.elapsed() >= limit * 1000)
            throw FeedbackError(loginError("expired_token"));
        QJsonObject o;
        try {
            o = loginPost(TOKEN_URL, {{"device_code", secret}, {"grant_type", DEVICE_GRANT}});
        } catch (const Unreachable &) {
            interval += 5;  // 잠깐 끊긴 것일 수 있어, 코드가 만료될 때까지 천천히 다시 물음
            continue;
        }
        job.check();  // 취소한 뒤에 도착한 토큰은 보관하지 않음
        if (std::optional<Tokens> fresh = parseTokens(o)) {
            std::lock_guard lock(mutex);
            keep(fresh);
            return fresh->access;
        }
        QString error = o["error"].toString();
        if (error == "slow_down")
            interval = std::max(interval + 5, o["interval"].toDouble());
        else if (error != "authorization_pending")
            throw FeedbackError(loginError(error));
    }
}

void Account::signOut() {
    std::lock_guard lock(mutex);
    tokens.reset();
    saved = true;
    store.remove();
}

void Account::expire() {
    std::lock_guard lock(mutex);
    keep(std::nullopt);
}

std::optional<Tokens> Account::load() {
    QJsonObject o;
    try {
        o = QJsonDocument::fromJson(store.load().value_or(QByteArray())).object();
    } catch (const CredentialError &) {
        // 접근을 거부했으면 다시 로그인함
    }
    if (o["access"].toString().isEmpty())
        return std::nullopt;
    return Tokens{o["access"].toString(), o["access_until"].toDouble(), o["refresh"].toString(), o["refresh_until"].toDouble()};
}

// 새 토큰으로 바로 바꿔 둠. 빈 값이면 버림. 저장하지 못하면 메모리에만 둠
void Account::keep(const std::optional<Tokens> &fresh) {
    tokens = fresh;
    saved = true;
    if (fresh) {
        try {
            store.save(QJsonDocument(QJsonObject{{"access", fresh->access}, {"access_until", fresh->accessUntil},
                                                 {"refresh", fresh->refresh}, {"refresh_until", fresh->refreshUntil}})
                           .toJson(QJsonDocument::Compact));
            return;
        } catch (const CredentialError &) {
            saved = false;
        }
    }
    try {
        store.remove();  // 무효가 된 옛 토큰을 남기지 않음
    } catch (const CredentialError &) {
    }
}

Account &appAccount() {
    static Account account(systemCredentials());
    return account;
}

// ---- 이슈 등록

Issue send(Account &account, Job &job, const Draft &draft, const QString &about, const Progress &progress) {
    std::optional<QString> token = account.token();
    bool signedInNow = !token;
    while (true) {
        if (!token)
            token = account.signIn(job, progress);
        job.startPost();
        progress(std::nullopt);
        // 응답을 받기 전에 앱이 꺼져도 다음에 켤 때 「이미 등록됐을 수 있음」으로 알 수 있게 먼저 적어 둠
        saveDraft({draft.title, draft.body, true});
        try {
            Issue issue = createIssue(*token, draft.title.trimmed(), issueBody(draft.body, about));
            saveDraft({});
            return issue;
        } catch (const MaybeRegistered &) {
            throw;
        } catch (const FeedbackError &e) {
            saveDraft(draft);  // 등록되지 않은 것이 확실하므로 보내기 전 상태로 되돌림
            if (signedInNow || !dynamic_cast<const Unauthorized *>(&e))
                throw;
        }
        // 토큰을 버리고 다시 로그인해 한 번만 더 보냄
        account.expire();
        token.reset();
        signedInNow = true;
        job.endPost();
    }
}
}
