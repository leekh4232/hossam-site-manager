// 여러 창이 함께 쓰는 도구(hsm/gui.py 의 「공통 도구」와 같음)
#pragma once

#include <QDialog>
#include <QHBoxLayout>
#include <QJsonArray>
#include <QJsonObject>
#include <QJsonValue>
#include <QLabel>
#include <QLineEdit>
#include <QPointer>
#include <QPushButton>
#include <QThreadPool>
#include <QVBoxLayout>
#include <functional>
#include <optional>
#include <stdexcept>
#include <type_traits>

class QCheckBox;
class QScrollArea;

extern const QString TITLE;
extern const QString VERSION;  // hsm/__init__.py 의 버전
// 밝은·어두운 바탕 어디에서나 읽히는 중간 밝기의 색
extern const QString GREEN, RED, ORANGE, GRAY;

// 사용자에게 그대로 보여 줄 오류
struct HsmError : std::runtime_error {
    explicit HsmError(const QString &message) : std::runtime_error(message.toStdString()) {}
};

// 관리자가 꺼져 있음(연결이 거절되거나 시간이 다 됨)
struct ConnectionError : std::runtime_error {
    explicit ConnectionError(const QString &message) : std::runtime_error(message.toStdString()) {}
};

using Failed = std::function<void(const QString &)>;

// 화면 대조 도구가 끔. 켜 두면 inBackground 가 아무 일도 하지 않음
extern bool g_noBackground;

namespace detail {
// 화면 스레드에서 f 를 부름. 그 사이 ctx 가 사라졌으면 부르지 않음
void toGui(const QPointer<QObject> &ctx, std::function<void()> f);
QString failure(const std::exception_ptr &e);
}

// work 를 다른 스레드에서 돌리고 결과를 화면 스레드로 돌려줌. ctx 가 사라지면 결과를 버림
template <typename Work, typename Done>
void inBackground(QObject *ctx, Work work, Done done, Failed failed) {
    if (g_noBackground)
        return;
    QPointer<QObject> guard(ctx);
    QThreadPool::globalInstance()->start([guard, work, done, failed]() mutable {
        using R = std::invoke_result_t<Work>;
        try {
            if constexpr (std::is_void_v<R>) {
                work();
                detail::toGui(guard, [done]() mutable { done(); });
            } else {
                R result = work();
                detail::toGui(guard, [done, result]() mutable { done(result); });
            }
        } catch (...) {
            QString message = detail::failure(std::current_exception());
            detail::toGui(guard, [failed, message] { failed(message); });
        }
    });
}

QString escapeHtml(const QString &text);  // Python 의 html.escape 와 같음
QString rstrip(QString text, QChar c);

QLabel *label(const QString &text = QString(), const QString &name = QString(), bool wrap = false);
QPushButton *button(const QString &text, std::function<void()> slot, const QString &kind = QString());
// stretch 번째 자리 앞을 빈칸으로 밀어냄. -1 이면 밀지 않음
QHBoxLayout *row(const QList<QWidget *> &widgets, int stretch = -1);
QLabel *colored(const QString &text, const QString &color);
// 자리가 모자라면 줄임표로 줄이는 한 줄 글. 전체는 도움말로 보임
QLabel *elided(const QString &text, const QString &name);
// 세로로만 미는 자리. 내용의 최소 폭보다 좁아지지 않아 오른쪽이 잘리지 않음
QScrollArea *scrolled(QLayout *layout);
// 입력 칸에 적힌 값 모두. 바뀌었는지 견줄 때 씀. NOT_INPUT 을 붙인 것은 뺌
QStringList typed(const QWidget *root);
extern const char *const NOT_INPUT;
// 적던 값을 버리고 닫을지 물음
bool askDiscard(QWidget *parent);

// 입력 칸 하나와 그 제목, 설명
class Field : public QWidget {
public:
    QLabel *note = nullptr;
};

// 입력 칸을 만드는 도구를 가진 창
class Form : public QDialog {
public:
    using QDialog::QDialog;
    // 적던 값이 있으면 물어본 뒤 닫음(Esc, X, 취소)
    void reject() override;

protected:
    void watchChanges() { before = typed(this); }  // 칸을 다 채운 뒤 부름. 부르지 않은 창은 묻지 않음
    std::optional<QStringList> before;
    QVBoxLayout *form = nullptr;

    QLineEdit *text(const QJsonValue &value = QJsonValue(), const QString &hint = QString());
    QLineEdit *number(const QJsonValue &value = QJsonValue(), const QString &hint = QString());
    Field *field(const QString &title, QWidget *w, const QString &hint = QString());
    QWidget *pair(const QList<QWidget *> &fields);
    QWidget *picker(QLineEdit *w, bool folder = false);
    void toggled(QCheckBox *check, const QList<QWidget *> &widgets);
};

// JSON 값을 Python 의 str() 처럼 글자로. None 은 빈 글자
QString str(const QJsonValue &v);
bool truthy(const QJsonValue &v);
