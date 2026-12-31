// 불편한 점 보내기: 로그인, 토큰 갱신, 이슈 등록, 쓰던 글, 창
// 실제 GitHub 과 자격 증명 저장소에는 닿지 않음. 데이터 폴더는 임시 폴더를 씀
#include "feedback.h"
#include "gui_feedback.h"

#include <QApplication>
#include <QDesktopServices>
#include <QJsonDocument>
#include <QMessageBox>
#include <QSemaphore>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QTest>
#include <QTimer>
#include <QUrlQuery>

using namespace feedback;

namespace {
const QJsonObject CODE{{"device_code", "DEV-SECRET"}, {"user_code", "ABCD-1234"},
                       {"verification_uri", "https://github.com/login/device"}, {"expires_in", 900}, {"interval", 5}};
const QJsonObject TOKEN{{"access_token", "ghu_new"}, {"expires_in", 28800}, {"refresh_token", "ghr_new"},
                        {"refresh_token_expires_in", 15897600}};
const QString ISSUE_URL = QStringLiteral("https://github.com/leekh4232/mallang-site-manager/issues/12");
const QJsonObject CREATED{{"number", 12}, {"html_url", ISSUE_URL}};
const Draft DRAFT{"제목", "내용", false};

QByteArray bytes(const QJsonObject &o) {
    return QJsonDocument(o).toJson(QJsonDocument::Compact);
}

QJsonObject object(const QByteArray &raw) {
    return QJsonDocument::fromJson(raw).object();
}

Answer answer(int status, const QJsonObject &body = {}, const Headers &headers = {}) {
    return {status, headers, bytes(body)};
}

// 메모리에만 두는 자격 증명 저장소. broken 이면 쓸 수 없는 저장소 흉내를 냄
class Store : public CredentialStore {
public:
    std::optional<QByteArray> value;
    bool broken = false;

    bool exists() override { return use().has_value(); }
    std::optional<QByteArray> load() override { return use(); }
    void save(const QByteArray &v) override { use() = v; }
    void remove() override { use().reset(); }

private:
    std::optional<QByteArray> &use() {
        if (broken)
            throw CredentialError("잠김");
        return value;
    }
};

QByteArray stored(double accessLeft = 3600) {
    const double now = QDateTime::currentSecsSinceEpoch();
    return bytes({{"access", "ghu_old"}, {"access_until", now + accessLeft}, {"refresh", "ghr_old"}, {"refresh_until", now + 86400}});
}

// 기다리지 않고 기다릴 시간만 적음
class FastJob : public Job {
public:
    QList<double> waits;
    void wait(double seconds) override {
        waits << seconds;
        check();
    }
};

struct Call {
    QString url;
    QByteArray data;
    Headers headers;
};

// 정해 둔 차례대로 답하는 가짜 서버
struct Server {
    QList<std::variant<Answer, NoAnswer>> answers;
    QList<Call> calls;

    Answer post(const QUrl &url, const QByteArray &data, const Headers &headers) {
        calls << Call{url.toString(), data, headers};
        if (answers.isEmpty())
            throw std::runtime_error("unexpected request");
        auto next = answers.takeFirst();
        if (auto *none = std::get_if<NoAnswer>(&next))
            throw *none;
        return std::get<Answer>(next);
    }
};

// 창이 뒤에서 시킨 일이 끝난 뒤에 Account 가 사라지게 함. Account 다음, 창 앞에 둠
struct WaitForBackground {
    ~WaitForBackground() { QThreadPool::globalInstance()->waitForDone(); }
};

// f 가 낸 E 의 글. 다른 오류이거나 오류가 없으면 빈 글
template <typename E, typename F>
QString thrown(F f) {
    try {
        f();
    } catch (const E &e) {
        return QString::fromUtf8(e.what());
    } catch (...) {
    }
    return {};
}
}

class TestFeedback : public QObject {
    Q_OBJECT

    QTemporaryDir dir;
    Server server;
    Post realPost;
    QList<QUrl> opened;

    Issue sendDraft(Account &account, Job &job, const Draft &draft = DRAFT, const Progress &progress = [](const auto &) {}) {
        return feedback::send(account, job, draft, "앱 1.0 · OS 1", progress);
    }

    // reply 가 비어 있으면 요청을 다 받은 뒤 답하지 않고 끊음. 본문까지 받은 요청의 수를 돌려줌
    int serve(const QByteArray &reply, const std::function<void(const QUrl &)> &use) {
        int received = 0;
        QTcpServer tcp;
        connect(&tcp, &QTcpServer::newConnection, &tcp, [&] {
            QTcpSocket *sock = tcp.nextPendingConnection();
            auto raw = std::make_shared<QByteArray>();
            connect(sock, &QTcpSocket::readyRead, sock, [&received, sock, raw, reply] {
                *raw += sock->readAll();
                if (!raw->endsWith("BODY"))
                    return;
                raw->clear();
                ++received;
                if (!reply.isEmpty())
                    sock->write(reply);
                sock->disconnectFromHost();
            });
        });
        if (!tcp.listen(QHostAddress::LocalHost))
            return -1;
        use(QUrl(QStringLiteral("http://127.0.0.1:%1/issues").arg(tcp.serverPort())));
        QTest::qWait(300);  // 늦게 다시 보내는 요청이 있으면 잡음
        return received;
    }

public Q_SLOTS:
    void openUrl(const QUrl &url) { opened << url; }  // 브라우저를 띄우지 않음

private Q_SLOTS:
    void initTestCase() {
        QVERIFY(dir.isValid());
        qputenv("HSM_DATA_DIR", dir.path().toUtf8());
        QDesktopServices::setUrlHandler("https", this, "openUrl");
        realPost = httpPost;
    }

    void init() {
        server = {};
        opened.clear();
        saveDraft({});
        httpPost = [this](const QUrl &u, const QByteArray &d, const Headers &h) { return server.post(u, d, h); };
    }

    // ---- 로그인과 갱신

    void firstSendSignsInThenRegisters() {
        Store store;
        Account account(store);
        FastJob job;
        QStringList seen;
        server.answers = {answer(200, CODE), answer(200, {{"error", "authorization_pending"}}),
                          answer(200, {{"error", "slow_down"}, {"interval", 10}}), answer(200, TOKEN), answer(201, CREATED)};
        Issue issue = sendDraft(account, job, DRAFT, [&](const auto &state) { seen << (state ? state->userCode : "보냄"); });
        QCOMPARE(issue.number, 12);
        QCOMPARE(issue.url, ISSUE_URL);
        QCOMPARE(seen, QStringList({"ABCD-1234", "보냄"}));
        QCOMPARE(job.waits, QList<double>({5, 5, 10}));
        QCOMPARE(object(*store.value)["refresh"].toString(), "ghr_new");
        const Call &last = server.calls.last();
        QCOMPARE(last.url, "https://api.github.com/repos/leekh4232/mallang-site-manager/issues");
        QCOMPARE(last.headers["Authorization"], QByteArray("Bearer ghu_new"));
        QCOMPARE(object(last.data), QJsonObject({{"title", "제목"}, {"body", "내용\n\n---\n\n앱 1.0 · OS 1"}}));
        QVERIFY(loadDraft().title.isEmpty());
    }

    void signInFailuresTellWhyWithoutSecrets_data() {
        QTest::addColumn<QString>("error");
        QTest::addColumn<QString>("text");
        QTest::newRow("expired") << "expired_token" << "시간이 지났습니다";
        QTest::newRow("denied") << "access_denied" << "취소했습니다";
        QTest::newRow("disabled") << "device_flow_disabled" << "로그인이 꺼져 있습니다";
        QTest::newRow("client") << "incorrect_client_credentials" << "설정이 맞지 않습니다";
        QTest::newRow("other") << "incorrect_device_code" << "incorrect_device_code";
    }
    void signInFailuresTellWhyWithoutSecrets() {
        QFETCH(QString, error);
        QFETCH(QString, text);
        Store store;
        Account account(store);
        FastJob job;
        saveDraft(DRAFT);
        server.answers = {answer(200, CODE), answer(200, {{"error", error}})};
        QString message = thrown<FeedbackError>([&] { sendDraft(account, job); });
        QVERIFY2(message.contains(text), qPrintable(message));
        QVERIFY(!message.contains("DEV-SECRET"));
        QCOMPARE(loadDraft().title, "제목");
    }

    void codeTimesOut() {
        Store store;
        Account account(store);
        FastJob job;
        QJsonObject code = CODE;
        code["expires_in"] = 0;
        server.answers = {answer(200, code)};
        QVERIFY(thrown<FeedbackError>([&] { sendDraft(account, job); }).contains("시간이 지났습니다"));
        QCOMPARE(server.calls.size(), 1);
    }

    void signInSurvivesShortDisconnection() {
        Store store;
        Account account(store);
        FastJob job;
        server.answers = {answer(200, CODE), NoAnswer{true}, answer(503), answer(200, TOKEN), answer(201, CREATED)};
        QCOMPARE(sendDraft(account, job).number, 12);
        QCOMPARE(job.waits, QList<double>({5, 10, 15}));
    }

    void cancelDuringSignInKeepsNothing() {
        Store store;
        Account account(store);
        FastJob job;
        server.answers = {answer(200, CODE)};
        QVERIFY(!thrown<Cancelled>([&] { sendDraft(account, job, DRAFT, [&](const auto &) { job.cancel(); }); }).isEmpty());
        QVERIFY(!store.value);
        QCOMPARE(server.calls.size(), 1);
    }

    void tokenArrivingAfterCancelIsDropped() {
        Store store;
        Account account(store);
        FastJob job;
        server.answers = {answer(200, CODE), answer(200, TOKEN)};
        httpPost = [&](const QUrl &u, const QByteArray &d, const Headers &h) {
            Answer a = server.post(u, d, h);
            if (server.calls.size() == 2)
                job.cancel();
            return a;
        };
        QVERIFY(!thrown<Cancelled>([&] { sendDraft(account, job); }).isEmpty());
        QVERIFY(!store.value && !account.signedIn());
    }

    void cancelIsRefusedOncePostingStarted() {
        Job job;
        job.startPost();
        QVERIFY(!job.cancel());
    }

    void refreshReplacesBothTokens() {
        Store store;
        store.value = stored(10);
        Account account(store);
        server.answers = {answer(200, TOKEN)};
        QCOMPARE(account.token().value_or(""), "ghu_new");
        QCOMPARE(account.token().value_or(""), "ghu_new");
        QCOMPARE(server.calls.size(), 1);
        QUrlQuery form(QString::fromLatin1(server.calls[0].data));
        QCOMPARE(form.queryItemValue("grant_type"), "refresh_token");
        QCOMPARE(form.queryItemValue("refresh_token"), "ghr_old");
        QCOMPARE(form.queryItems().size(), 3);  // client_id 까지. client secret 은 보내지 않음
        QCOMPARE(object(*store.value)["access"].toString(), "ghu_new");
    }

    void rejectedRefreshNeedsSignInButDisconnectionKeepsLogin() {
        Store store;
        store.value = stored(10);
        Account account(store);
        server.answers = {NoAnswer{false}, answer(200, {{"error", "bad_refresh_token"}})};
        QString message = thrown<FeedbackError>([&] { account.token(); });
        QVERIFY(!message.isEmpty() && !message.contains("ghr_old"));
        QVERIFY(store.value);
        QVERIFY(!account.token());
        QVERIFY(!store.value);
    }

    void unusableStoreKeepsLoginInMemoryOnly() {
        Store store;
        store.broken = true;
        Account account(store);
        FastJob first, second;
        server.answers = {answer(200, CODE), answer(200, TOKEN), answer(201, CREATED), answer(201, CREATED)};
        sendDraft(account, first);
        QVERIFY(account.signedIn() && !account.saved);
        QCOMPARE(sendDraft(account, second).number, 12);  // 다시 로그인하지 않음
    }

    void rejectedTokenSignsInAgainOnce() {
        Store store;
        store.value = stored();
        Account account(store);
        FastJob job;
        server.answers = {answer(401), answer(200, CODE), answer(200, TOKEN), answer(401)};
        QVERIFY(!thrown<FeedbackError>([&] { sendDraft(account, job); }).isEmpty());
        QVERIFY(server.answers.isEmpty());
        QCOMPARE(loadDraft().title, "제목");
        QVERIFY(!loadDraft().uncertain);
    }

    // ---- 이슈 등록의 실패

    void definiteFailuresKeepDraftAndAllowResend_data() {
        QTest::addColumn<int>("status");  // 0 이면 연결하지 못함
        QTest::addColumn<QByteArray>("header");
        QTest::addColumn<QString>("text");
        QTest::newRow("offline") << 0 << QByteArray() << "연결하지 못해";
        QTest::newRow("403") << 403 << QByteArray() << "GitHub의 답: from-github";
        QTest::newRow("403 limit") << 403 << QByteArray("retry-after") << "조금 뒤에";
        QTest::newRow("429") << 429 << QByteArray() << "조금 뒤에";
        QTest::newRow("404") << 404 << QByteArray() << "HTTP 404";
        QTest::newRow("410") << 410 << QByteArray() << "이슈를 받지 않습니다";
        QTest::newRow("422") << 422 << QByteArray() << "제목이나 내용";
        QTest::newRow("redirect") << 307 << QByteArray() << "HTTP 307";
    }
    void definiteFailuresKeepDraftAndAllowResend() {
        QFETCH(int, status);
        QFETCH(QByteArray, header);
        QFETCH(QString, text);
        Store store;
        store.value = stored();
        Account account(store);
        FastJob job;
        if (status)
            server.answers = {answer(status, {{"message", "from-github"}}, header.isEmpty() ? Headers() : Headers{{header, "60"}})};
        else
            server.answers = {NoAnswer{false}};
        QString message = thrown<FeedbackError>([&] { sendDraft(account, job); });
        QVERIFY2(message.contains(text), qPrintable(message));
        QVERIFY(!message.contains("ghu_old"));
        QCOMPARE(server.calls.size(), 1);
        QCOMPARE(loadDraft().title, "제목");
        QVERIFY(!loadDraft().uncertain);
    }

    void missingAnswerIsMarkedAndNeverResent_data() {
        QTest::addColumn<int>("status");  // 0 이면 응답 없음
        QTest::newRow("no answer") << 0;
        QTest::newRow("502") << 502;
        QTest::newRow("201 without number") << 201;
    }
    void missingAnswerIsMarkedAndNeverResent() {
        QFETCH(int, status);
        Store store;
        store.value = stored();
        Account account(store);
        FastJob job;
        if (status)
            server.answers = {answer(status)};
        else
            server.answers = {NoAnswer{true}};
        QVERIFY(!thrown<MaybeRegistered>([&] { sendDraft(account, job); }).isEmpty());
        QCOMPARE(server.calls.size(), 1);
        QCOMPARE(loadDraft().body, "내용");
        QVERIFY(loadDraft().uncertain);
    }

    void laterDefiniteFailureDoesNotHideEarlierDoubt() {
        Store store;
        store.value = stored();
        Account account(store);
        FastJob job;
        server.answers = {answer(403)};
        QVERIFY(!thrown<FeedbackError>([&] { sendDraft(account, job, {"제목", "내용", true}); }).isEmpty());
        QVERIFY(loadDraft().uncertain);
    }

    // ---- 실제 통신 함수(이 컴퓨터 안의 가짜 서버)

    void droppedConnectionIsNotResentByQt() {
        std::optional<bool> sent;
        int received = serve({}, [&](const QUrl &url) {
            try {
                realPost(url, "BODY", {});
            } catch (const NoAnswer &e) {
                sent = e.sent;
            }
        });
        QCOMPARE(received, 1);
        QCOMPARE(sent, std::optional(true));
    }

    void redirectIsNotFollowed() {
        Answer a;
        int received = serve("HTTP/1.1 307 Moved\r\nLocation: /other\r\nRetry-After: 60\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                             [&](const QUrl &url) { a = realPost(url, "BODY", {}); });
        QCOMPARE(received, 1);
        QCOMPARE(a.status, 307);
        QCOMPARE(a.body, QByteArray("{}"));
        QCOMPARE(a.headers.value("retry-after"), QByteArray("60"));
    }

    void refusedConnectionWasNotSent() {
        QTcpServer tcp;
        QVERIFY(tcp.listen(QHostAddress::LocalHost));
        QUrl url(QStringLiteral("http://127.0.0.1:%1/").arg(tcp.serverPort()));
        tcp.close();
        std::optional<bool> sent;
        try {
            realPost(url, "BODY", {});
        } catch (const NoAnswer &e) {
            sent = e.sent;
        }
        QCOMPARE(sent, std::optional(false));
    }

    // ---- 창

    void dialogShowsWhatIsSentAndResult() {
        Store store;
        store.value = stored();
        Account account(store);
        server.answers = {answer(201, CREATED)};
        WaitForBackground wait;
        FeedbackDialog d(nullptr, account);
        QVERIFY(!d.sendButton->isEnabled());
        d.title->setText("제목");
        d.sendButton->click();
        QTRY_VERIFY(d.status->text().contains("#12"));
        QVERIFY(d.title->text().isEmpty());
        QVERIFY(object(server.calls[0].data)["body"].toString().endsWith(d.about));
        QTRY_VERIFY(!d.signOutButton->isHidden());
    }

    void dialogKeepsTextAndAsksBeforeResend() {
        Store store;
        store.value = stored();
        Account account(store);
        server.answers = {NoAnswer{true}};
        WaitForBackground wait;
        FeedbackDialog d(nullptr, account);
        d.title->setText("제목");
        d.sendButton->click();
        QTRY_VERIFY(d.status->text().contains("이미 등록됐을 수 있습니다"));
        QCOMPARE(d.title->text(), "제목");
        // 다시 보낼지 묻는 창에서 「취소」를 누름
        bool asked = false;
        QTimer press;
        connect(&press, &QTimer::timeout, this, [&] {
            auto *box = qobject_cast<QMessageBox *>(QApplication::activeModalWidget());
            if (!box)
                return;
            press.stop();
            asked = true;
            box->escapeButton()->click();
        });
        press.start(20);
        d.sendButton->click();
        QVERIFY(asked);
        QCOMPARE(server.calls.size(), 1);
        d.reject();
        FeedbackDialog again(nullptr, account);
        QCOMPARE(again.title->text(), "제목");
        QVERIFY(again.status->text().contains("결과를 받지 못했습니다"));
    }

    void dialogCancelsSignIn() {
        Store store;
        Account account(store);
        server.answers = {answer(200, CODE)};
        WaitForBackground wait;
        FeedbackDialog d(nullptr, account);
        d.title->setText("제목");
        d.sendButton->click();
        QTRY_COMPARE(d.code->text(), "ABCD-1234");
        QCOMPARE(opened, QList<QUrl>({QUrl("https://github.com/login/device")}));
        d.closeButton->click();
        QVERIFY(d.status->text().contains("취소했습니다"));
        QVERIFY(d.login->isHidden() && d.sendButton->isEnabled());
        QCOMPARE(loadDraft().title, "제목");
        QVERIFY(QThreadPool::globalInstance()->waitForDone(3000));
        QCOMPARE(server.calls.size(), 1);
    }

    void dialogCannotCloseWhilePosting() {
        Store store;
        store.value = stored();
        Account account(store);
        QSemaphore arrived, release;
        httpPost = [&](const QUrl &, const QByteArray &, const Headers &) {
            arrived.release();
            release.tryAcquire(1, 5000);
            return answer(201, CREATED);
        };
        WaitForBackground wait;
        FeedbackDialog d(nullptr, account);
        d.title->setText("제목");
        d.sendButton->click();
        const bool started = arrived.tryAcquire(1, 5000);
        d.reject();
        const QString refused = d.status->text();
        const bool marked = loadDraft().uncertain;  // 응답 전에 앱이 꺼져도 알 수 있음
        release.release();
        QVERIFY(started && marked);
        QVERIFY(refused.contains("이미 GitHub에 보내는 중입니다"));
        QTRY_VERIFY(d.status->text().contains("#12"));
    }
};

QTEST_MAIN(TestFeedback)
#include "test_feedback.moc"
