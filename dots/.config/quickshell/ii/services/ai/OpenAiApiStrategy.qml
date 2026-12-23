import QtQuick

ApiStrategy {
    property bool isReasoning: false
    property var toolCall: null // The name comes first, and the arguments afterwards in pieces
    
    function buildEndpoint(model: AiModel): string {
        // console.log("[AI] Endpoint: " + model.endpoint);
        return model.endpoint;
    }

    function buildRequestData(model: AiModel, messages, systemPrompt: string, temperature: real, tools: list<var>, filePath: string) {
        let baseData = {
            "model": model.model,
            "messages": [
                {role: "system", content: systemPrompt},
                ...messages.map(message => {
                    return {
                        "role": message.role,
                        "content": message.rawContent,
                    }
                }),
            ],
            "stream": true,
            "tools": tools,
            "temperature": temperature,
        };
        return model.extraParams ? Object.assign({}, baseData, model.extraParams) : baseData;
    }

    function takeToolCall(message) {
        const { id, name, args } = toolCall;
        toolCall = null;
        let parsed = {};
        try { parsed = JSON.parse(args || "{}") ?? {}; } catch (e) { console.log("[AI] OpenAI: Arguments of", name, "are not JSON"); }
        const text = `\n\n[[ Function: ${name}(${JSON.stringify(parsed, null, 2)}) ]]\n`;
        message.rawContent += text;
        message.content += text;
        message.functionName = name;
        return { name, args: parsed, id };
    }

    function parseResponseLine(line, message) {
        // Remove 'data: ' prefix if present and trim whitespace
        let cleanData = line.trim();
        if (cleanData.startsWith("data:")) {
            cleanData = cleanData.slice(5).trim();
        }

        // console.log("[AI] OpenAI: Data:", cleanData);
        
        // Handle special cases
        if (!cleanData || cleanData.startsWith(":")) return {};
        if (cleanData === "[DONE]") {
            return toolCall ? { functionCall: takeToolCall(message), finished: true } : { finished: true };
        }
        
        // Real stuff
        try {
            const dataJson = JSON.parse(cleanData);

            // Error response handling
            if (dataJson.error) {
                const errorMsg = `**Error**: ${dataJson.error.message || JSON.stringify(dataJson.error)}`;
                message.rawContent += errorMsg;
                message.content += errorMsg;
                return { finished: true };
            }

            let newContent = "";

            const choice = dataJson.choices?.[0];
            const responseContent = choice?.delta?.content || dataJson.message?.content;
            const responseReasoning = choice?.delta?.reasoning || choice?.delta?.reasoning_content;

            // Only the first one: a request for permission fits in each answer
            const part = choice?.delta?.tool_calls?.find(call => (call.index ?? 0) === 0);
            if (part) {
                toolCall = toolCall ?? { id: part.id, name: "", args: "" };
                toolCall.name += part.function?.name ?? "";
                toolCall.args += part.function?.arguments ?? "";
            }

            if (responseContent && responseContent.length > 0) {
                if (isReasoning) {
                    isReasoning = false;
                    const endBlock = "\n\n</think>\n\n";
                    message.content += endBlock;
                    message.rawContent += endBlock;
                }
                newContent = responseContent;
            } else if (responseReasoning && responseReasoning.length > 0) {
                if (!isReasoning) {
                    isReasoning = true;
                    const startBlock = "\n\n<think>\n\n";
                    message.rawContent += startBlock;
                    message.content += startBlock;
                }
                newContent = responseReasoning;
            }

            message.content += newContent;
            message.rawContent += newContent;

            if (toolCall && choice?.finish_reason) return { functionCall: takeToolCall(message) };

            // Usage metadata
            if (dataJson.usage) {
                return {
                    tokenUsage: {
                        input: dataJson.usage.prompt_tokens ?? -1,
                        output: dataJson.usage.completion_tokens ?? -1,
                        total: dataJson.usage.total_tokens ?? -1
                    }
                };
            }

            if (dataJson.done) {
                return { finished: true };
            }
            
        } catch (e) {
            console.log("[AI] OpenAI: Could not parse line: ", e);
            message.rawContent += line;
            message.content += line;
        }
        
        return {};
    }
    
    function onRequestFinished(message) {
        // OpenAI format doesn't need special finish handling
        return {};
    }
    
    function reset() {
        isReasoning = false;
        toolCall = null;
    }

}
